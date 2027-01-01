//! The meeting itself.

mod settings;

use std::collections::HashMap;

use gpui::{
    AnyElement, App, AppContext, ClipboardItem, Context, Div, Entity, EventEmitter, FocusHandle,
    InteractiveElement, IntoElement, KeyBinding, ParentElement, Render, ScrollHandle, SharedString,
    StatefulInteractiveElement, Styled, Subscription, Task, WeakEntity, Window, actions, div,
    prelude::FluentBuilder, px,
};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::menu::{DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_component::notification::Notification;
use gpui_component::{Disableable, Icon, Sizable, WindowExt};
use gpui_kit_assets::IconName;

use meet_core::MeetingLink;
use meet_rtc::{
    AudioDevice, AudioDevices, CameraSource, CameraState, ChatEntry, Command, Encryption,
    JoinRequest, Meeting, MeetingEvent, ParticipantView, ScreenSource, Snapshot, Status, VideoFeed,
};
use meet_ui::{ParticipantTile, TileKind, VideoFit, VideoView, grid, theme};

use crate::api::Services;
use crate::appearance;
use crate::cameras;
use crate::pre_join::Ticket;

const CHAT_WIDTH: f32 = 320.;
const HEADER_HEIGHT: f32 = 48.;
const CONTROLS_HEIGHT: f32 = 72.;
const STRIP_WIDTH: f32 = 220.;
const GAP: f32 = 8.;

actions!(meet, [ToggleMicrophone, ToggleCamera]);

#[cfg(target_os = "macos")]
const SHORTCUTS: [&str; 2] = ["cmd-shift-a", "cmd-shift-v"];
#[cfg(not(target_os = "macos"))]
const SHORTCUTS: [&str; 2] = ["ctrl-shift-a", "ctrl-shift-v"];

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys(key_bindings());
}

/// The shortcuts of the web app.
fn key_bindings() -> [KeyBinding; 2] {
    let [microphone, camera] = SHORTCUTS;
    [
        KeyBinding::new(microphone, ToggleMicrophone, Some("Room")),
        KeyBinding::new(camera, ToggleCamera, Some("Room")),
    ]
}
/// Emitted once the meeting is over; without an `error` the user left.
pub struct RoomClosed {
    pub error: Option<SharedString>,
}

pub struct RoomView {
    services: Services,
    meeting: Meeting,
    link: Option<MeetingLink>,
    /// Whether the user has a passphrase, not whether everyone encrypts.
    is_encrypted: bool,
    status: Status,
    snapshot: Snapshot,
    videos: HashMap<u64, Entity<VideoView>>,
    camera: Option<CameraSource>,
    cameras: Vec<CameraSource>,
    audio_devices: AudioDevices,
    /// Unset until the user picks one.
    microphone_id: Option<String>,
    speaker_id: Option<String>,
    screens: Vec<ScreenSource>,
    chat: Vec<ChatEntry>,
    chat_input: Entity<InputState>,
    chat_scroll: ScrollHandle,
    is_chat_open: bool,
    unread: usize,
    recording_request: Option<Task<()>>,
    focus: FocusHandle,
    _events: Task<()>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<RoomClosed> for RoomView {}

impl RoomView {
    pub fn new(
        services: Services,
        ticket: Ticket,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_encrypted = ticket.passphrase.is_some();
        let (meeting, mut events) = Meeting::join(
            &services.runtime,
            JoinRequest {
                server_url: ticket.server_url,
                token: ticket.token,
                passphrase: ticket.passphrase,
                microphone: ticket.microphone,
                microphone_id: ticket.microphone_id.clone(),
                camera: ticket.camera.clone().filter(|_| ticket.camera_on),
                background: ticket.background,
            },
        );
        let events = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.recv().await {
                let handled = this.update_in(cx, |this, window, cx| {
                    this.on_event(event, window, cx);
                });
                if handled.is_err() {
                    break;
                }
            }
        });

        let chat_input = cx.new(|cx| InputState::new(window, cx).placeholder("Send a message"));
        let on_enter = cx.subscribe_in(&chat_input, window, |this, _, event, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.send_chat(window, cx);
            }
        });
        // Say goodbye when the window closes, or the others see a frozen tile
        // until the server notices.
        let on_quit = cx.on_app_quit(|this, _| {
            this.meeting.send(Command::Leave);
            this.meeting.closed()
        });

        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let mut this = Self {
            services,
            meeting,
            link: ticket.link,
            is_encrypted,
            status: Status::Connecting,
            snapshot: Snapshot::default(),
            videos: HashMap::new(),
            camera: ticket.camera,
            cameras: ticket.cameras,
            audio_devices: AudioDevices::default(),
            microphone_id: ticket.microphone_id,
            speaker_id: None,
            screens: Vec::new(),
            chat: Vec::new(),
            chat_input,
            chat_scroll: ScrollHandle::new(),
            is_chat_open: false,
            unread: 0,
            recording_request: None,
            focus,
            _events: events,
            _subscriptions: vec![on_enter, on_quit],
        };
        this.refresh_screens(cx);
        this
    }

    fn on_event(&mut self, event: MeetingEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            MeetingEvent::Status(status) => self.status = status,
            MeetingEvent::Snapshot(snapshot) => {
                if snapshot.is_recording && !self.snapshot.is_recording {
                    let note = Notification::info("This meeting is being recorded");
                    window.push_notification(note, cx);
                }
                // A camera may have gone off because it was unplugged.
                if snapshot.local.camera != self.snapshot.local.camera {
                    self.refresh_cameras(cx);
                }
                self.snapshot = snapshot;
                self.sync_videos(window, cx);
            }
            MeetingEvent::AudioDevices(devices) => self.audio_devices = devices,
            MeetingEvent::Chat(entry) => {
                if !self.is_chat_open && !entry.is_local {
                    self.unread += 1;
                }
                self.chat.push(entry);
                self.chat_scroll.scroll_to_bottom();
            }
            MeetingEvent::Warning(message) => {
                window.push_notification(Notification::warning(message), cx);
            }
            MeetingEvent::Ended { error } => cx.emit(RoomClosed {
                error: error.map(Into::into),
            }),
        }
        cx.notify();
    }

    /// Keeps exactly one view per feed, so that videos survive layout changes.
    fn sync_videos(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let feeds: Vec<(VideoFeed, VideoFit)> = self
            .snapshot
            .participants
            .iter()
            .flat_map(|participant| {
                let camera = participant.camera.clone().map(|f| (f, VideoFit::Cover));
                let screen = participant.screen.clone().map(|f| (f, VideoFit::Contain));
                camera.into_iter().chain(screen)
            })
            .collect();
        self.videos
            .retain(|id, _| feeds.iter().any(|(feed, _)| feed.id() == *id));
        for (feed, fit) in feeds {
            self.videos
                .entry(feed.id())
                .or_insert_with(|| cx.new(|cx| VideoView::new(feed, fit, window, cx)));
        }
    }

    fn toggle_microphone(&mut self) {
        let on = !self.snapshot.local.microphone;
        self.meeting.send(Command::SetMicrophone(on));
    }

    fn toggle_camera(&mut self) {
        // While it is starting, a second click cancels that.
        let is_off = self.snapshot.local.camera == CameraState::Off;
        let camera = self.camera.clone().filter(|_| is_off);
        self.meeting.send(Command::SetCamera(camera));
    }

    fn select_microphone(&mut self, id: &str, cx: &mut Context<Self>) {
        self.microphone_id = Some(id.to_owned());
        self.meeting.send(Command::SelectMicrophone(id.to_owned()));
        cx.notify();
    }

    fn select_speaker(&mut self, id: &str, cx: &mut Context<Self>) {
        self.speaker_id = Some(id.to_owned());
        self.meeting.send(Command::SelectSpeaker(id.to_owned()));
        cx.notify();
    }

    fn select_camera(&mut self, camera: &CameraSource, cx: &mut Context<Self>) {
        self.camera = Some(camera.clone());
        if self.snapshot.local.camera != CameraState::Off {
            self.meeting.send(Command::SetCamera(self.camera.clone()));
        }
        cx.notify();
    }

    fn send_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.chat_input.read(cx).value().trim().to_owned();
        if text.is_empty() || self.status == Status::Connecting {
            return;
        }
        self.meeting.send(Command::SendChat(text));
        self.chat_input
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn toggle_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.is_chat_open = !self.is_chat_open;
        self.unread = 0;
        if self.is_chat_open {
            self.chat_scroll.scroll_to_bottom();
            self.chat_input
                .update(cx, |input, cx| input.focus(window, cx));
        } else {
            self.focus.focus(window, cx);
        }
        cx.notify();
    }

    fn toggle_recording(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(link) = &self.link else { return };
        let room = link.room.clone();
        let services = self.services.clone();
        let on = !self.snapshot.is_recording;
        self.recording_request = Some(cx.spawn_in(window, async move |this, cx| {
            let result = services.set_recording(on, &room).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.recording_request = None;
                if let Err(err) = result {
                    window.push_notification(Notification::error(err.to_string()), cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn copy_link(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(link) = &self.link {
            let url = link.to_url(&self.services.api_url);
            cx.write_to_clipboard(ClipboardItem::new_string(url));
            window.push_notification(Notification::success("Meeting link copied"), cx);
        }
    }

    /// Windows come and go, so the list is read again whenever it may be needed.
    /// Looks for cameras that were plugged in or out.
    fn refresh_cameras(&mut self, cx: &mut Context<Self>) {
        let listing = self.services.runtime.spawn_blocking(meet_rtc::list_cameras);
        cx.spawn(async move |this, cx| {
            let cameras = listing.await.ok().flatten();
            let _ = this.update(cx, |this, cx| {
                if let Some(cameras) = cameras {
                    this.show_cameras(cameras, cx);
                }
            });
        })
        .detach();
    }

    fn show_cameras(&mut self, cameras: Vec<CameraSource>, cx: &mut Context<Self>) {
        let is_on = self.snapshot.local.camera != CameraState::Off;
        let camera = cameras::choose(self.camera.as_ref(), is_on, &self.cameras, &cameras);
        if is_on && camera != self.camera {
            // Nobody should be seen by a camera they did not choose.
            self.meeting.send(Command::SetCamera(None));
        }
        self.camera = camera;
        self.cameras = cameras;
        cx.notify();
    }

    fn refresh_screens(&mut self, cx: &mut Context<Self>) {
        let listing = self.services.runtime.spawn_blocking(meet_rtc::list_screens);
        cx.spawn(async move |this, cx| {
            let screens = listing.await.unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                this.screens = screens;
                cx.notify();
            });
        })
        .detach();
    }

    fn tile(&self, participant: &ParticipantView, kind: TileKind) -> ParticipantTile {
        let feed = match kind {
            TileKind::Camera => &participant.camera,
            TileKind::Screen => &participant.screen,
        };
        let video = feed
            .as_ref()
            .and_then(|feed| self.videos.get(&feed.id()).cloned());
        let tile = ParticipantTile::new(participant, kind, video);
        if self.is_encrypted {
            tile.in_encrypted_meeting(participant.encryption)
        } else {
            tile
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let title = match &self.link {
            Some(link) => link.room.clone(),
            None => "Custom server".to_owned(),
        };
        let status = match self.status {
            Status::Connecting => Some("Connecting…"),
            Status::Reconnecting => Some("Reconnecting…"),
            Status::Connected => None,
        };
        div()
            .h(px(HEADER_HEIGHT))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(title)
            .when(self.link.is_some(), |this| {
                this.child(
                    Button::new("copy-link")
                        .ghost()
                        .icon(IconName::Copy)
                        .tooltip("Copy meeting link")
                        .on_click(cx.listener(|this, _, window, cx| this.copy_link(window, cx))),
                )
            })
            .when(self.is_encrypted, |this| {
                let pill = |label| pill(label, theme::border(cx));
                this.child(if is_fully_encrypted(&self.snapshot.participants) {
                    pill("Encrypted")
                } else {
                    pill("Not fully encrypted").text_color(theme::warning(cx))
                })
            })
            .when(self.snapshot.is_recording, |this| {
                this.child(pill("Recording", theme::danger(cx)).text_color(gpui::white()))
            })
            .children(status.map(|status| pill(status, theme::border(cx))))
            .child(div().flex_1())
            .child(appearance::menu(cx))
    }

    fn stage(&self, window: &Window) -> AnyElement {
        let participants = &self.snapshot.participants;
        let cameras = participants
            .iter()
            .map(|participant| self.tile(participant, TileKind::Camera));
        let mut screens = participants
            .iter()
            .filter(|participant| participant.screen.is_some())
            .map(|participant| self.tile(participant, TileKind::Screen));

        // A shared screen takes the stage and everyone else moves to the side.
        if let Some(screen) = screens.next() {
            let strip = screens.chain(cameras).map(|tile| {
                div()
                    .flex_none()
                    .w_full()
                    .h(px(STRIP_WIDTH * 9. / 16.))
                    .child(tile)
            });
            return div()
                .size_full()
                .flex()
                .gap(px(GAP))
                .child(div().flex_1().min_w_0().child(screen))
                .child(
                    div()
                        .id("strip")
                        .w(px(STRIP_WIDTH))
                        .flex_none()
                        .h_full()
                        .flex()
                        .flex_col()
                        .gap(px(GAP))
                        .overflow_y_scroll()
                        .children(strip),
                )
                .into_any_element();
        }

        let viewport = window.viewport_size();
        let chat_width = if self.is_chat_open { CHAT_WIDTH } else { 0. };
        let layout = grid::arrange(
            participants.len(),
            viewport.width.as_f32() - chat_width - 2. * GAP,
            viewport.height.as_f32() - HEADER_HEIGHT - CONTROLS_HEIGHT,
            GAP,
        );
        let tiles = cameras.map(|tile| {
            div()
                .w(px(layout.tile_width))
                .h(px(layout.tile_height))
                .child(tile)
        });
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    // A pixel to spare, or rounding could wrap a row early.
                    .w(px(layout.row_width + 1.))
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .gap(px(GAP))
                    .children(tiles),
            )
            .into_any_element()
    }
    fn chat_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let messages = self.chat.iter().map(|entry| {
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_size(px(12.))
                        .text_color(theme::muted_text(cx))
                        .child(div().truncate().child(if entry.is_local {
                            "You".to_owned()
                        } else {
                            entry.sender.clone()
                        }))
                        .when(self.is_encrypted && !entry.is_encrypted, |this| {
                            this.child(
                                div()
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .gap(px(4.))
                                    .text_color(theme::warning(cx))
                                    .child(Icon::new(IconName::LockOpen).xsmall())
                                    .child("Not encrypted"),
                            )
                        }),
                )
                .child(div().text_size(px(14.)).child(entry.text.clone()))
        });
        div()
            .w(px(CHAT_WIDTH))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .border_l_1()
            .border_color(theme::border(cx))
            .child(
                div()
                    .id("messages")
                    .track_scroll(&self.chat_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .children(messages),
            )
            .child(
                div()
                    .flex()
                    .gap(px(8.))
                    .p(px(12.))
                    .child(div().flex_1().child(Input::new(&self.chat_input)))
                    .child(
                        Button::new("send")
                            .icon(IconName::Send)
                            .tooltip("Send")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.send_chat(window, cx)),
                            ),
                    ),
            )
    }

    fn controls(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let local = self.snapshot.local;
        let is_ready = self.status != Status::Connecting;
        let is_recording = self.snapshot.is_recording;
        div()
            .h(px(CONTROLS_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .child(
                Button::new("microphone")
                    .icon(if local.microphone {
                        IconName::Mic
                    } else {
                        IconName::MicOff
                    })
                    .label("Microphone")
                    .tooltip(SHORTCUTS[0])
                    .disabled(!is_ready)
                    .on_click(cx.listener(|this, _, _, _| this.toggle_microphone())),
            )
            .child(Self::audio_menu(cx))
            .child(
                Button::new("camera")
                    .icon(camera_icon(local.camera))
                    .label("Camera")
                    .tooltip(SHORTCUTS[1])
                    .disabled(!is_ready || self.camera.is_none())
                    .on_click(cx.listener(|this, _, _, _| this.toggle_camera())),
            )
            .child(Self::camera_menu(cx))
            .child(self.screen_button(is_ready, cx))
            .child(
                div()
                    .relative()
                    .child(
                        Button::new("chat")
                            .icon(IconName::MessageSquareText)
                            .label("Chat")
                            .on_click(
                                cx.listener(|this, _, window, cx| this.toggle_chat(window, cx)),
                            ),
                    )
                    .when(self.unread > 0, |this| {
                        this.child(unread_badge(self.unread, cx))
                    }),
            )
            .child(
                Button::new("settings")
                    .icon(IconName::Settings)
                    .label("Settings")
                    .disabled(!is_ready)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.refresh_cameras(cx);
                        settings::open(&cx.entity(), window, cx);
                    })),
            )
            // An encrypted meeting cannot be recorded: the server has no key.
            .when(self.link.is_some() && !self.is_encrypted, |this| {
                this.child(
                    Button::new("record")
                        .label(if is_recording {
                            "Stop recording"
                        } else {
                            "Record"
                        })
                        .loading(self.recording_request.is_some())
                        .disabled(!is_ready || self.recording_request.is_some())
                        .on_click(
                            cx.listener(|this, _, window, cx| this.toggle_recording(window, cx)),
                        ),
                )
            })
            .child(
                Button::new("leave")
                    .danger()
                    .icon(IconName::PhoneOff)
                    .label("Leave")
                    .on_click(cx.listener(|this, _, _, _| this.meeting.send(Command::Leave))),
            )
    }

    fn audio_menu(cx: &mut Context<Self>) -> impl IntoElement {
        let room = cx.weak_entity();
        Button::new("audio-devices")
            .ghost()
            .icon(IconName::ChevronUp)
            .tooltip("Audio devices")
            .dropdown_menu(move |menu, _, cx| {
                let menu = microphone_items(menu.label("Microphone"), &room, cx);
                speaker_items(menu.separator().label("Speaker"), &room, cx)
            })
    }

    fn camera_menu(cx: &mut Context<Self>) -> impl IntoElement {
        let room = cx.weak_entity();
        let button = Button::new("cameras")
            .ghost()
            .icon(IconName::ChevronUp)
            .tooltip("Cameras");
        // A button cannot have both a tooltip and a listener of its own.
        div()
            .id("camera-menu")
            .on_hover(cx.listener(|this, is_hovered, _, cx| {
                if *is_hovered {
                    this.refresh_cameras(cx);
                }
            }))
            .child(button.dropdown_menu(move |menu, _, cx| camera_items(menu, &room, cx)))
    }

    fn screen_button(&self, is_ready: bool, cx: &mut Context<Self>) -> AnyElement {
        if self.snapshot.local.screen {
            return Button::new("stop-share")
                .icon(IconName::ScreenShareOff)
                .label("Stop sharing")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.meeting.send(Command::ShareScreen(None));
                    this.refresh_screens(cx);
                }))
                .into_any_element();
        }
        let this = cx.weak_entity();
        let screens = self.screens.clone();
        Button::new("share")
            .icon(IconName::ScreenShare)
            .label("Share screen")
            .disabled(!is_ready)
            .on_hover(cx.listener(|this, is_hovered, _, cx| {
                if *is_hovered {
                    this.refresh_screens(cx);
                }
            }))
            .dropdown_menu(move |menu, _, _| {
                screens
                    .iter()
                    .fold(menu.scrollable(true).max_h(px(360.)), |menu, screen| {
                        let this = this.clone();
                        let choice = screen.clone();
                        menu.item(PopupMenuItem::new(screen.title.clone()).on_click(
                            move |_, _, cx| {
                                let command = Command::ShareScreen(Some(choice.clone()));
                                let _ = this.update(cx, |this, _| this.meeting.send(command));
                            },
                        ))
                    })
            })
            .into_any_element()
    }
}

fn microphone_items(menu: PopupMenu, room: &WeakEntity<RoomView>, cx: &App) -> PopupMenu {
    let Some(view) = room.upgrade() else {
        return menu;
    };
    let view = view.read(cx);
    let selected = view.microphone_id.as_deref();
    let devices = &view.audio_devices.microphones;
    audio_items(menu, devices, selected, room, RoomView::select_microphone)
}

fn speaker_items(menu: PopupMenu, room: &WeakEntity<RoomView>, cx: &App) -> PopupMenu {
    let Some(view) = room.upgrade() else {
        return menu;
    };
    let view = view.read(cx);
    let selected = view.speaker_id.as_deref();
    let devices = &view.audio_devices.speakers;
    audio_items(menu, devices, selected, room, RoomView::select_speaker)
}

fn audio_items(
    menu: PopupMenu,
    devices: &[AudioDevice],
    selected: Option<&str>,
    room: &WeakEntity<RoomView>,
    select: fn(&mut RoomView, &str, &mut Context<RoomView>),
) -> PopupMenu {
    devices.iter().fold(menu, |menu, device| {
        let room = room.clone();
        let id = device.id.clone();
        menu.item(
            PopupMenuItem::new(device.name.clone())
                .checked(selected == Some(device.id.as_str()))
                .on_click(move |_, _, cx| {
                    let _ = room.update(cx, |room, cx| select(room, &id, cx));
                }),
        )
    })
}

fn camera_icon(camera: CameraState) -> IconName {
    match camera {
        CameraState::Off => IconName::VideoOff,
        CameraState::Starting => IconName::LoaderCircle,
        CameraState::On => IconName::Video,
    }
}

fn camera_items(menu: PopupMenu, room: &WeakEntity<RoomView>, cx: &App) -> PopupMenu {
    let Some(view) = room.upgrade() else {
        return menu;
    };
    let view = view.read(cx);
    view.cameras.iter().fold(menu, |menu, camera| {
        let room = room.clone();
        let choice = camera.clone();
        menu.item(
            PopupMenuItem::new(camera.name().to_owned())
                .checked(view.camera.as_ref() == Some(camera))
                .on_click(move |_, _, cx| {
                    let _ = room.update(cx, |room, cx| room.select_camera(&choice, cx));
                }),
        )
    })
}

/// The number of unread messages, on the corner of the chat button's icon.
fn unread_badge(unread: usize, cx: &App) -> Div {
    // Grows to the left, or a longer number would hide the icon.
    div()
        .absolute()
        .top(px(3.))
        .left_0()
        .w(px(18.))
        .flex()
        .justify_end()
        .child(
            div()
                .flex_none()
                .h(px(15.))
                .min_w(px(15.))
                .px(px(3.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(theme::accent(cx))
                .text_color(gpui::white())
                .text_size(px(10.))
                .child(badge_text(unread)),
        )
}

/// Whether nobody is known to send anything that others could listen in on.
fn is_fully_encrypted(participants: &[ParticipantView]) -> bool {
    participants
        .iter()
        .all(|participant| participant.encryption != Encryption::Unencrypted)
}

fn badge_text(unread: usize) -> String {
    if unread > 99 {
        "99+".to_owned()
    } else {
        unread.to_string()
    }
}

fn pill(label: &'static str, color: gpui::Hsla) -> Div {
    div()
        .px(px(8.))
        .py(px(2.))
        .rounded_full()
        .bg(color)
        .text_size(px(12.))
        .child(label)
}

impl Render for RoomView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .key_context("Room")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &ToggleMicrophone, _, _| this.toggle_microphone()))
            .on_action(cx.listener(|this, _: &ToggleCamera, _, _| this.toggle_camera()))
            .size_full()
            .flex()
            .flex_col()
            .child(self.header(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .px(px(GAP))
                            .child(self.stage(window)),
                    )
                    .when(self.is_chat_open, |this| this.child(self.chat_panel(cx))),
            )
            .child(self.controls(cx))
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use meet_rtc::Quality;

    use super::*;

    #[rstest]
    #[case::one(1, "1")]
    #[case::most(99, "99")]
    #[case::too_many(100, "99+")]
    fn badge_text_should_stay_short(#[case] unread: usize, #[case] expected: &str) {
        assert_eq!(badge_text(unread), expected);
    }

    #[rstest]
    #[case::nobody(&[], true)]
    #[case::encrypted(&[Encryption::Encrypted, Encryption::Unknown], true)]
    #[case::other_key(&[Encryption::Encrypted, Encryption::Undecryptable], true)]
    #[case::one_without(&[Encryption::Encrypted, Encryption::Unencrypted], false)]
    fn is_fully_encrypted_should_tell(#[case] encryption: &[Encryption], #[case] expected: bool) {
        let participants: Vec<_> = encryption
            .iter()
            .map(|encryption| ParticipantView {
                identity: String::new(),
                name: String::new(),
                is_local: false,
                is_speaking: false,
                is_muted: false,
                quality: Quality::Good,
                encryption: *encryption,
                camera: None,
                screen: None,
            })
            .collect();
        assert_eq!(is_fully_encrypted(&participants), expected);
    }

    /// GPUI panics on a shortcut it cannot parse.
    #[test]
    fn key_bindings_should_parse() {
        assert_eq!(key_bindings().len(), SHORTCUTS.len());
    }
}
