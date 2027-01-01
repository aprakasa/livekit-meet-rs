//! The settings dialog: devices and what is behind the user.

use gpui::{
    App, AppContext, Context, Entity, InteractiveElement, IntoElement, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Subscription, WeakEntity, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::button::Button;
use gpui_component::menu::DropdownMenu;
use gpui_component::{Disableable, WindowExt};
use gpui_kit_assets::IconName;

use meet_rtc::{AudioDevice, Background, CameraState, Command};
use meet_ui::theme;

use super::{RoomView, camera_icon, camera_items, microphone_items, speaker_items};

use crate::background::{self, BackgroundTiles};

const WIDTH: f32 = 640.;
const PREVIEW_HEIGHT: f32 = 180.;
/// The dialog's title and margins, which the content has to leave room for.
const DIALOG_CHROME: f32 = 144.;

struct Settings {
    room: WeakEntity<RoomView>,
    backgrounds: BackgroundTiles,
    _room_changes: Subscription,
}

pub fn open(room: &Entity<RoomView>, window: &mut Window, cx: &mut App) {
    let settings = cx.new(|cx| Settings::new(room, cx));
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("Settings")
            .w(px(WIDTH))
            .margin_top(px(48.))
            .child(settings.clone())
    });
}

impl Settings {
    fn new(room: &Entity<RoomView>, cx: &mut Context<Self>) -> Self {
        Self {
            room: room.downgrade(),
            backgrounds: BackgroundTiles::new(),
            _room_changes: cx.observe(room, |_, _, cx| cx.notify()),
        }
    }

    fn preview(room: &RoomView, cx: &App) -> impl IntoElement {
        let video = room
            .snapshot
            .participants
            .iter()
            .find(|participant| participant.is_local)
            .and_then(|participant| participant.camera.as_ref())
            .and_then(|feed| room.videos.get(&feed.id()).cloned());
        let is_off = video.is_none();
        div()
            .w_full()
            .h(px(PREVIEW_HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .bg(theme::background(cx))
            .children(
                video.map(|video| div().w(px(PREVIEW_HEIGHT * 16. / 9.)).h_full().child(video)),
            )
            .when(is_off, |this| {
                this.text_color(theme::muted_text(cx))
                    .child("Your camera is off")
            })
    }

    fn background_tiles(&self, selected: Background, cx: &App) -> impl IntoElement {
        let room = self.room.clone();
        let choose = move |background, cx: &mut App| {
            background::remember(background);
            let _ = room.update(cx, |room, _| {
                room.meeting.send(Command::SetBackground(background));
            });
        };
        self.backgrounds.render(selected, choose, cx)
    }

    fn camera(&self, room: &RoomView) -> impl IntoElement {
        let camera = room.snapshot.local.camera;
        let name = match &room.camera {
            Some(camera) => camera.name().to_owned(),
            None => "No camera".to_owned(),
        };
        let (toggled, listed) = (self.room.clone(), self.room.clone());
        let hovered = self.room.clone();
        row()
            .child(
                Button::new("settings-camera")
                    .icon(camera_icon(camera))
                    .label(match camera {
                        CameraState::Off => "Turn on",
                        CameraState::Starting => "Cancel",
                        CameraState::On => "Turn off",
                    })
                    .disabled(room.camera.is_none())
                    .on_click(move |_, _, cx| {
                        let _ = toggled.update(cx, |room, _| room.toggle_camera());
                    }),
            )
            .child(
                Button::new("settings-cameras")
                    .label(name)
                    .dropdown_caret(true)
                    .on_hover(move |is_hovered, _, cx| {
                        if *is_hovered {
                            let _ = hovered.update(cx, RoomView::refresh_cameras);
                        }
                    })
                    .dropdown_menu(move |menu, _, cx| camera_items(menu, &listed, cx)),
            )
    }

    fn microphone(&self, room: &RoomView) -> impl IntoElement {
        let is_on = room.snapshot.local.microphone;
        let name = device_name(
            &room.audio_devices.microphones,
            room.audio_devices.microphone_id.as_deref(),
        );
        let (toggled, listed) = (self.room.clone(), self.room.clone());
        row()
            .child(
                Button::new("settings-microphone")
                    .icon(if is_on {
                        IconName::Mic
                    } else {
                        IconName::MicOff
                    })
                    .label(if is_on { "Mute" } else { "Unmute" })
                    .on_click(move |_, _, cx| {
                        let _ = toggled.update(cx, |room, _| room.toggle_microphone());
                    }),
            )
            .child(
                Button::new("settings-microphones")
                    .label(name)
                    .dropdown_caret(true)
                    .on_hover(refresh_audio_devices(&self.room))
                    .dropdown_menu(move |menu, _, cx| microphone_items(menu, &listed, cx)),
            )
    }

    fn speaker(&self, room: &RoomView) -> impl IntoElement {
        let name = device_name(
            &room.audio_devices.speakers,
            room.audio_devices.speaker_id.as_deref(),
        );
        let listed = self.room.clone();
        row().child(
            Button::new("settings-speakers")
                .label(name)
                .dropdown_caret(true)
                .on_hover(refresh_audio_devices(&self.room))
                .dropdown_menu(move |menu, _, cx| speaker_items(menu, &listed, cx)),
        )
    }
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = div()
            .id("settings")
            .flex()
            .flex_col()
            .gap(px(12.))
            .max_h(window.viewport_size().height - px(DIALOG_CHROME))
            .overflow_y_scroll();
        let Some(room) = self.room.upgrade() else {
            return content;
        };
        let room = room.read(cx);
        content
            .child(heading("Camera"))
            .child(Self::preview(room, cx))
            .child(self.camera(room))
            .child(note("Background effects", cx))
            .child(self.background_tiles(room.snapshot.local.background, cx))
            .child(heading("Microphone"))
            .child(self.microphone(room))
            .child(note(
                "Noise suppression and echo cancellation are always on.",
                cx,
            ))
            .child(heading("Speaker & headphones"))
            .child(self.speaker(room))
    }
}

fn refresh_audio_devices(
    room: &WeakEntity<RoomView>,
) -> impl Fn(&bool, &mut Window, &mut App) + use<> {
    let room = room.clone();
    move |is_hovered, _, cx| {
        if *is_hovered {
            let _ = room.update(cx, |room, _| room.refresh_audio_devices());
        }
    }
}

fn heading(text: &'static str) -> impl IntoElement {
    div()
        .flex_none()
        .text_size(px(16.))
        .font_weight(gpui::FontWeight::SEMIBOLD)
        .child(text)
}

fn note(text: &'static str, cx: &App) -> impl IntoElement {
    div()
        .flex_none()
        .text_size(px(13.))
        .text_color(theme::muted_text(cx))
        .child(text)
}

fn row() -> gpui::Div {
    div().flex_none().flex().gap(px(8.))
}

/// Until the user picks a device, the system decides.
fn device_name(devices: &[AudioDevice], selected: Option<&str>) -> SharedString {
    devices
        .iter()
        .find(|device| Some(device.id.as_str()) == selected)
        .map_or("System default".into(), |device| device.name.clone().into())
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::chosen(Some("b"), "Headset")]
    #[case::none_chosen(None, "System default")]
    #[case::unplugged(Some("c"), "System default")]
    fn device_name_should_follow_the_choice(#[case] selected: Option<&str>, #[case] name: &str) {
        let devices = [("a", "Built-in"), ("b", "Headset")].map(|(id, name)| AudioDevice {
            id: id.to_owned(),
            name: name.to_owned(),
        });
        assert_eq!(device_name(&devices, selected), name);
    }
}
