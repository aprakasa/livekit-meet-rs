//! A participant's place in the room.

use gpui::{
    App, Entity, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::{Icon, Sizable};
use gpui_kit_assets::IconName;

use meet_rtc::{Encryption, ParticipantView, Quality};

use crate::{VideoView, theme};

/// Which of a participant's videos a tile shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TileKind {
    /// The camera, or initials while it is off.
    Camera,
    /// The shared screen.
    Screen,
}

/// One participant's camera or shared screen, filling its parent.
#[derive(IntoElement)]
pub struct ParticipantTile {
    name: SharedString,
    initials: SharedString,
    kind: TileKind,
    is_speaking: bool,
    is_muted: bool,
    quality: Quality,
    encryption_warning: Option<(IconName, &'static str)>,
    video: Option<Entity<VideoView>>,
}

impl ParticipantTile {
    /// `video` is the view of the participant's feed of this `kind`, if any.
    #[must_use]
    pub fn new(
        participant: &ParticipantView,
        kind: TileKind,
        video: Option<Entity<VideoView>>,
    ) -> Self {
        let name = &participant.name;
        let label = match (kind, participant.is_local) {
            (TileKind::Camera, true) => format!("{name} (you)"),
            (TileKind::Camera, false) => name.clone(),
            (TileKind::Screen, true) => "Your screen".to_owned(),
            (TileKind::Screen, false) => format!("{name}'s screen"),
        };
        Self {
            name: label.into(),
            initials: initials(name).into(),
            kind,
            is_speaking: kind == TileKind::Camera && participant.is_speaking,
            is_muted: kind == TileKind::Camera && participant.is_muted,
            quality: participant.quality,
            encryption_warning: None,
            video,
        }
    }

    /// Points out media that breaks the promise of an encrypted meeting. Leave
    /// this out in other meetings, where nobody expects encryption.
    #[must_use]
    pub fn in_encrypted_meeting(mut self, encryption: Encryption) -> Self {
        self.encryption_warning = encryption_warning(encryption);
        self
    }
}

impl RenderOnce for ParticipantTile {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let has_video = self.video.is_some();
        let badge = div()
            .absolute()
            .left(px(8.))
            .bottom(px(8.))
            .max_w_full()
            .px(px(8.))
            .py(px(4.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(4.))
            .bg(gpui::black().opacity(0.7))
            .text_color(gpui::white())
            .text_size(px(13.))
            .when(self.kind == TileKind::Screen, |this| {
                this.child(Icon::new(IconName::ScreenShare).small())
            })
            .when(self.is_muted, |this| {
                this.child(
                    Icon::new(IconName::MicOff)
                        .small()
                        .text_color(theme::danger_on_video()),
                )
            })
            .child(div().truncate().child(self.name));

        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .rounded(px(8.))
            .bg(theme::surface(cx))
            .text_color(theme::text(cx))
            .children(self.video)
            .when(!has_video, |this| {
                this.flex().items_center().justify_center().child(
                    div()
                        .size(px(72.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme::border(cx))
                        .text_size(px(26.))
                        .child(self.initials),
                )
            })
            .child(badge)
            .when_some(self.encryption_warning, |this, (icon, warning)| {
                this.child(
                    div()
                        .absolute()
                        .left(px(8.))
                        .top(px(8.))
                        .max_w_full()
                        .px(px(8.))
                        .py(px(4.))
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .rounded(px(4.))
                        .bg(gpui::black().opacity(0.7))
                        .text_color(theme::warning_on_video())
                        .text_size(px(13.))
                        .child(Icon::new(icon).small())
                        .child(div().truncate().child(warning)),
                )
            })
            .when(self.quality != Quality::Good, |this| {
                let color = match self.quality {
                    Quality::Lost => theme::danger(cx),
                    _ => theme::warning(cx),
                };
                this.child(
                    div()
                        .absolute()
                        .right(px(8.))
                        .bottom(px(10.))
                        .child(Icon::new(IconName::WifiLow).small().text_color(color)),
                )
            })
            // Drawn on top, as the video would cover a border of the tile itself.
            .when(self.is_speaking, |this| {
                this.child(
                    div()
                        .absolute()
                        .size_full()
                        .top_0()
                        .left_0()
                        .rounded(px(8.))
                        .border_2()
                        .border_color(theme::accent(cx)),
                )
            })
    }
}

fn encryption_warning(encryption: Encryption) -> Option<(IconName, &'static str)> {
    match encryption {
        Encryption::Unknown | Encryption::Encrypted => None,
        Encryption::Unencrypted => Some((IconName::LockOpen, "Not encrypted")),
        Encryption::Undecryptable => Some((IconName::KeyRound, "Passphrase may differ")),
    }
}

/// The first letters of the first two words.
fn initials(name: &str) -> String {
    name.split_whitespace()
        .filter_map(|word| word.chars().next())
        .take(2)
        .flat_map(char::to_uppercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::nothing_published(Encryption::Unknown, None)]
    #[case::encrypted(Encryption::Encrypted, None)]
    #[case::unencrypted(Encryption::Unencrypted, Some("Not encrypted"))]
    #[case::other_key(Encryption::Undecryptable, Some("Passphrase may differ"))]
    fn encryption_warning_should_return(
        #[case] encryption: Encryption,
        #[case] expected: Option<&str>,
    ) {
        let text = encryption_warning(encryption).map(|(_, text)| text);
        assert_eq!(text, expected);
    }

    #[rstest]
    #[case::two_words_at_most("ayu putri lestari", "AP")]
    #[case::one_word("Émile", "É")]
    #[case::blank("  ", "")]
    fn initials_should_return(#[case] name: &str, #[case] expected: &str) {
        assert_eq!(initials(name), expected);
    }
}
