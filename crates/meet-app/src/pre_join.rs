//! The second screen: name and devices.

use std::time::Duration;

use gpui::{
    AnyElement, App, AppContext, Context, Entity, EventEmitter, InteractiveElement, IntoElement,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Subscription, Task,
    Window, div, prelude::FluentBuilder, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{Disableable, Sizable};
use gpui_kit_assets::IconName;

use meet_core::MeetingLink;
use meet_rtc::{AudioDevice, Background, CameraSource, Microphones};
use meet_ui::theme;

use crate::api::Services;
use crate::background::{self, BackgroundTiles};
use crate::cameras;
use crate::home::{Destination, card, column, corner_menu, error_text};
use crate::preview::Preview;

/// How often to look for devices that were plugged in or out.
const DEVICE_INTERVAL: Duration = Duration::from_secs(2);

/// Everything needed to enter a room.
#[derive(Clone)]
pub struct Ticket {
    pub server_url: String,
    pub token: String,
    pub passphrase: Option<String>,
    pub microphone: bool,
    /// `None` leaves the choice to the system.
    pub microphone_id: Option<String>,
    pub camera_on: bool,
    /// The camera to use whenever it is turned on.
    pub camera: Option<CameraSource>,
    pub cameras: Vec<CameraSource>,
    /// What others see behind the user, from the first frame on.
    pub background: Background,
    /// Absent for custom servers, which have no link to share.
    pub link: Option<MeetingLink>,
}

pub enum PreJoinEvent {
    Back,
    Join(Box<Ticket>),
}

/// Asks for a name and devices before entering the meeting.
pub struct PreJoin {
    services: Services,
    destination: Destination,
    name: Entity<InputState>,
    microphone: bool,
    microphone_id: Option<String>,
    microphones: Vec<AudioDevice>,
    camera_on: bool,
    camera: Option<CameraSource>,
    cameras: Vec<CameraSource>,
    background: Background,
    backgrounds: BackgroundTiles,
    preview: Entity<Preview>,
    error: Option<SharedString>,
    joining: Option<Task<()>>,
    _list_microphones: Task<()>,
    _list_cameras: Task<()>,
    _subscription: Subscription,
}

impl EventEmitter<PreJoinEvent> for PreJoin {}

impl PreJoin {
    pub fn new(
        services: Services,
        destination: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| InputState::new(window, cx).placeholder("Your name"));
        name.update(cx, |name, cx| name.focus(window, cx));
        let subscription = cx.subscribe(&name, |this, _, event, cx| match event {
            InputEvent::PressEnter { .. } => this.join(cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        });

        let runtime = services.runtime.clone();
        let list_microphones = cx.spawn(async move |this, cx| {
            let mut opened = None;
            loop {
                let listing = runtime.spawn_blocking(move || {
                    let microphones = opened.or_else(Microphones::open);
                    let list = microphones.as_ref().map(Microphones::list);
                    (microphones, list.unwrap_or_default())
                });
                let Ok((kept, microphones)) = listing.await else {
                    break;
                };
                opened = kept;
                let shown = this.update(cx, |this, cx| this.show_microphones(microphones, cx));
                if shown.is_err() {
                    break;
                }
                cx.background_executor().timer(DEVICE_INTERVAL).await;
            }
        });
        let preview = cx.new(|_| Preview::new(services.runtime.clone()));
        let runtime = services.runtime.clone();
        let list_cameras = cx.spawn_in(window, async move |this, cx| {
            loop {
                let listing = runtime.spawn_blocking(meet_rtc::list_cameras);
                let cameras = listing.await.ok().flatten();
                let shown = this.update_in(cx, |this, window, cx| {
                    if let Some(cameras) = cameras {
                        this.show_cameras(cameras, window, cx);
                    }
                });
                if shown.is_err() {
                    break;
                }
                cx.background_executor().timer(DEVICE_INTERVAL).await;
            }
        });
        Self {
            services,
            destination,
            name,
            microphone: true,
            microphone_id: None,
            microphones: Vec::new(),
            camera_on: false,
            camera: None,
            cameras: Vec::new(),
            background: background::load(),
            backgrounds: BackgroundTiles::new(),
            preview,
            error: None,
            joining: None,
            _list_microphones: list_microphones,
            _list_cameras: list_cameras,
            _subscription: subscription,
        }
    }

    fn show_microphones(&mut self, microphones: Vec<AudioDevice>, cx: &mut Context<Self>) {
        if microphones == self.microphones {
            return;
        }
        // Without the chosen one, the system decides again.
        self.microphone_id = self
            .microphone_id
            .take()
            .filter(|id| microphones.iter().any(|microphone| microphone.id == *id));
        self.microphones = microphones;
        cx.notify();
    }

    fn show_cameras(
        &mut self,
        cameras: Vec<CameraSource>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if cameras == self.cameras {
            return;
        }
        let is_first = self.cameras.is_empty();
        let chosen = self.camera.as_ref();
        let camera = cameras::choose(chosen, self.camera_on, &self.cameras, &cameras);
        if is_first {
            // Without a real camera, video starts turned off.
            self.camera_on = matches!(camera, Some(CameraSource::Device { .. }));
        } else if camera != self.camera {
            // Nobody should be seen by a camera they did not choose.
            self.camera_on = false;
        }
        self.cameras = cameras;
        if camera != self.camera {
            self.camera = camera;
            self.update_preview(window, cx);
        }
        cx.notify();
    }

    fn update_preview(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let camera = self.camera.clone().filter(|_| self.camera_on);
        self.preview.update(cx, |preview, cx| {
            preview.show(camera, self.background, window, cx);
        });
    }

    fn needs_name(&self) -> bool {
        // A custom token already carries the name.
        matches!(self.destination, Destination::Meeting(_))
    }

    fn can_join(&self, cx: &Context<Self>) -> bool {
        self.joining.is_none()
            && (!self.needs_name() || !self.name.read(cx).value().trim().is_empty())
    }

    fn join(&mut self, cx: &mut Context<Self>) {
        if !self.can_join(cx) {
            return;
        }
        let link = match &self.destination {
            Destination::Custom {
                server_url,
                token,
                passphrase,
            } => {
                let ticket = Ticket {
                    passphrase: passphrase.clone(),
                    ..self.ticket(server_url.clone(), token.clone())
                };
                cx.emit(PreJoinEvent::Join(Box::new(ticket)));
                return;
            }
            Destination::Meeting(link) => link.clone(),
        };

        let services = self.services.clone();
        let name = self.name.read(cx).value().trim().to_owned();
        self.error = None;
        self.joining = Some(cx.spawn(async move |this, cx| {
            let result = services.connection_details(&link.room, &name).await;
            let _ = this.update(cx, |this, cx| {
                this.joining = None;
                match result {
                    Ok(details) => cx.emit(PreJoinEvent::Join(Box::new(Ticket {
                        passphrase: link.passphrase.clone(),
                        link: Some(link),
                        ..this.ticket(details.server_url, details.participant_token)
                    }))),
                    Err(err) => this.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Takes the devices as they are now. The user can still turn them off while
    /// the server is being asked.
    fn ticket(&self, server_url: String, token: String) -> Ticket {
        Ticket {
            server_url,
            token,
            passphrase: None,
            microphone: self.microphone,
            microphone_id: self.microphone_id.clone(),
            camera_on: self.camera_on,
            camera: self.camera.clone(),
            cameras: self.cameras.clone(),
            background: self.background,
            link: None,
        }
    }
    fn devices(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let (mic_icon, mic_label) = if self.microphone {
            (IconName::Mic, "Microphone on")
        } else {
            (IconName::MicOff, "Microphone off")
        };
        let (camera_icon, camera_label) = if self.camera_on {
            (IconName::Video, "Camera on")
        } else {
            (IconName::VideoOff, "Camera off")
        };
        let microphone = Button::new("microphone")
            .flex_1()
            .icon(mic_icon)
            .label(mic_label)
            .on_click(cx.listener(|this, _, _, cx| {
                this.microphone = !this.microphone;
                cx.notify();
            }));
        let camera = Button::new("camera")
            .flex_1()
            .icon(camera_icon)
            .label(camera_label)
            .disabled(self.camera.is_none())
            .on_click(cx.listener(|this, _, window, cx| {
                this.camera_on = !this.camera_on;
                this.update_preview(window, cx);
                cx.notify();
            }));
        let with_menu = |toggle: Button, menu: AnyElement| {
            div().flex_1().flex().gap(px(2.)).child(toggle).child(menu)
        };
        div()
            .flex()
            .gap(px(8.))
            .child(with_menu(
                microphone,
                self.microphone_menu(cx).into_any_element(),
            ))
            .child(with_menu(camera, self.camera_menu(cx).into_any_element()))
    }

    fn microphone_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let system_default = (None, "System default".to_owned());
        let devices = self.microphones.iter();
        let choices = std::iter::once(system_default)
            .chain(devices.map(|device| (Some(device.id.clone()), device.name.clone())))
            .collect();
        let button = Button::new("microphones")
            .tooltip("Microphones")
            .disabled(self.microphones.is_empty());
        device_menu(
            button,
            choices,
            self.microphone_id.clone(),
            cx,
            |this, id, _, _| {
                this.microphone_id = id;
            },
        )
    }

    fn camera_menu(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let choices = self
            .cameras
            .iter()
            .map(|camera| (Some(camera.clone()), camera.name().to_owned()))
            .collect();
        let button = Button::new("cameras")
            .tooltip("Cameras")
            .disabled(self.cameras.is_empty());
        device_menu(
            button,
            choices,
            self.camera.clone(),
            cx,
            |this, camera, window, cx| {
                this.camera = camera;
                this.update_preview(window, cx);
            },
        )
    }

    fn background_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let choose = move |background, cx: &mut App| {
            background::remember(background);
            let _ = this.update(cx, |this, cx| {
                this.background = background;
                this.preview.read(cx).set_background(background);
                cx.notify();
            });
        };
        column()
            .gap(px(6.))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(theme::muted_text(cx))
                    .child("Background"),
            )
            .child(self.backgrounds.render(self.background, choose, cx))
    }
}

/// Lets the user choose one of the devices, which come with their names.
fn device_menu<T: Clone + PartialEq + 'static>(
    button: Button,
    choices: Vec<(Option<T>, String)>,
    selected: Option<T>,
    cx: &mut Context<PreJoin>,
    choose: fn(&mut PreJoin, Option<T>, &mut Window, &mut Context<PreJoin>),
) -> impl IntoElement + use<T> {
    let this = cx.weak_entity();
    button
        .icon(IconName::ChevronDown)
        .dropdown_menu(move |menu, _, _| {
            choices.iter().fold(menu, |menu, (device, name)| {
                let this = this.clone();
                let choice = device.clone();
                menu.item(
                    PopupMenuItem::new(name.clone())
                        .checked(selected == *device)
                        .on_click(move |_, window, cx| {
                            let _ = this.update(cx, |this, cx| {
                                choose(this, choice.clone(), window, cx);
                                cx.notify();
                            });
                        }),
                )
            })
        })
}

impl Render for PreJoin {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (title, encrypted) = match &self.destination {
            Destination::Meeting(link) => (link.room.clone(), link.passphrase.is_some()),
            Destination::Custom {
                server_url,
                passphrase,
                ..
            } => (server_url.clone(), passphrase.is_some()),
        };
        let heading = column()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(14.))
                    .text_color(theme::muted_text(cx))
                    .child(if encrypted {
                        "Joining an end-to-end encrypted meeting"
                    } else {
                        "Joining"
                    }),
            )
            .child(div().text_size(px(22.)).truncate().child(title));

        let card = card(cx)
            .child(heading)
            .when(self.needs_name(), |this| this.child(Input::new(&self.name)))
            .child(self.preview.clone())
            .child(self.devices(cx))
            .child(self.background_picker(cx))
            .when_some(self.error.as_ref(), |this, error| {
                this.child(error_text(error, cx))
            })
            .child(
                Button::new("join")
                    .primary()
                    .large()
                    .w_full()
                    .label("Join meeting")
                    .loading(self.joining.is_some())
                    .disabled(!self.can_join(cx))
                    .on_click(cx.listener(|this, _, _, cx| this.join(cx))),
            )
            .child(
                Button::new("back")
                    .ghost()
                    .w_full()
                    .label("Back")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PreJoinEvent::Back))),
            );
        div()
            .size_full()
            .relative()
            .child(
                // In a low window, the card is taller than the screen.
                div().id("pre-join").size_full().overflow_y_scroll().child(
                    div()
                        .min_h_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .py(px(16.))
                        .child(card),
                ),
            )
            .child(corner_menu(cx))
    }
}
