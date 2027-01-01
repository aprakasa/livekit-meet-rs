//! The second screen: name and devices.

use gpui::{
    App, AppContext, Context, Entity, EventEmitter, IntoElement, ParentElement, Render,
    SharedString, Styled, Subscription, Task, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{Disableable, Sizable};
use gpui_kit_assets::IconName;

use meet_core::MeetingLink;
use meet_rtc::{Background, CameraSource};
use meet_ui::theme;

use crate::api::Services;
use crate::background::{self, BackgroundTiles};
use crate::home::{Destination, card, column, corner_menu, error_text};

/// Everything needed to enter a room.
#[derive(Clone)]
pub struct Ticket {
    pub server_url: String,
    pub token: String,
    pub passphrase: Option<String>,
    pub microphone: bool,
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
    camera_on: bool,
    camera: Option<CameraSource>,
    cameras: Vec<CameraSource>,
    background: Background,
    backgrounds: BackgroundTiles,
    error: Option<SharedString>,
    joining: Option<Task<()>>,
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

        let listing = services.runtime.spawn_blocking(meet_rtc::list_cameras);
        let list_cameras = cx.spawn(async move |this, cx| {
            let cameras = listing.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                // Without a real camera, video starts turned off.
                this.camera_on = matches!(cameras.first(), Some(CameraSource::Device { .. }));
                this.camera = cameras.first().cloned();
                this.cameras = cameras;
                cx.notify();
            });
        });
        Self {
            services,
            destination,
            name,
            microphone: true,
            camera_on: false,
            camera: None,
            cameras: Vec::new(),
            background: background::load(),
            backgrounds: BackgroundTiles::new(),
            error: None,
            joining: None,
            _list_cameras: list_cameras,
            _subscription: subscription,
        }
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
        let ticket = Ticket {
            server_url: String::new(),
            token: String::new(),
            passphrase: None,
            microphone: self.microphone,
            camera_on: self.camera_on,
            camera: self.camera.clone(),
            cameras: self.cameras.clone(),
            background: self.background,
            link: None,
        };
        let link = match &self.destination {
            Destination::Custom {
                server_url,
                token,
                passphrase,
            } => {
                cx.emit(PreJoinEvent::Join(Box::new(Ticket {
                    server_url: server_url.clone(),
                    token: token.clone(),
                    passphrase: passphrase.clone(),
                    ..ticket
                })));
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
                        server_url: details.server_url,
                        token: details.participant_token,
                        passphrase: link.passphrase.clone(),
                        link: Some(link),
                        ..ticket
                    }))),
                    Err(err) => this.error = Some(err.to_string().into()),
                }
                cx.notify();
            });
        }));
        cx.notify();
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
        div()
            .flex()
            .gap(px(8.))
            .child(
                Button::new("microphone")
                    .flex_1()
                    .icon(mic_icon)
                    .label(mic_label)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.microphone = !this.microphone;
                        cx.notify();
                    })),
            )
            .child(
                Button::new("camera")
                    .flex_1()
                    .icon(camera_icon)
                    .label(camera_label)
                    .disabled(self.camera.is_none())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.camera_on = !this.camera_on;
                        cx.notify();
                    })),
            )
    }

    fn camera_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let label = match &self.camera {
            Some(camera) => camera.name().to_owned(),
            None => "Looking for cameras…".to_owned(),
        };
        let this = cx.weak_entity();
        let cameras = self.cameras.clone();
        let selected = self.camera.clone();
        Button::new("camera-picker")
            .w_full()
            .label(label)
            .dropdown_caret(true)
            .disabled(self.cameras.is_empty())
            .dropdown_menu(move |menu, _, _| {
                cameras.iter().fold(menu, |menu, camera| {
                    let this = this.clone();
                    let choice = camera.clone();
                    menu.item(
                        PopupMenuItem::new(camera.name().to_owned())
                            .checked(selected.as_ref() == Some(camera))
                            .on_click(move |_, _, cx| {
                                let _ = this.update(cx, |this, cx| {
                                    this.camera = Some(choice.clone());
                                    cx.notify();
                                });
                            }),
                    )
                })
            })
    }

    fn background_picker(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.weak_entity();
        let choose = move |background, cx: &mut App| {
            background::remember(background);
            let _ = this.update(cx, |this, cx| {
                this.background = background;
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

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .relative()
            .child(corner_menu(cx))
            .child(
                card(cx)
                    .child(heading)
                    .when(self.needs_name(), |this| this.child(Input::new(&self.name)))
                    .child(self.devices(cx))
                    .child(self.camera_picker(cx))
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
                    ),
            )
    }
}
