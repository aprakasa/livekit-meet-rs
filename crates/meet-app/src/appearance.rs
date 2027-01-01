//! Whether the app is light, dark, or like the rest of the system.

use gpui::{Anchor, App, Global, IntoElement, Window, WindowAppearance};
use gpui_component::button::{Button, ButtonVariants};
use gpui_component::menu::{DropdownMenu, PopupMenuItem};
use gpui_component::{Side, ThemeMode};
use gpui_kit_assets::IconName;

use meet_ui::theme;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Appearance {
    #[default]
    System,
    Light,
    Dark,
}

impl Global for Appearance {}

impl Appearance {
    const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];

    fn name(self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Light => "Light",
            Self::Dark => "Dark",
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::System => IconName::Monitor,
            Self::Light => IconName::Sun,
            Self::Dark => IconName::Moon,
        }
    }

    /// What to use instead of the system's appearance, if anything.
    fn forced(self) -> Option<WindowAppearance> {
        match self {
            Self::System => None,
            Self::Light => Some(WindowAppearance::Light),
            Self::Dark => Some(WindowAppearance::Dark),
        }
    }

    fn mode(self, system: WindowAppearance) -> ThemeMode {
        self.forced().unwrap_or(system).into()
    }
}

/// Applies the appearance, and keeps up when the system's changes.
pub fn init(window: &mut Window, cx: &mut App) {
    choose(Appearance::default(), window, cx);
    window.observe_window_appearance(apply).detach();
}

fn choose(appearance: Appearance, window: &mut Window, cx: &mut App) {
    cx.set_global(appearance);
    // Only macOS can recolour the title bar; elsewhere it stays the system's.
    cx.set_window_appearance(appearance.forced());
    apply(window, cx);
}

fn apply(window: &mut Window, cx: &mut App) {
    let appearance = *cx.global::<Appearance>();
    theme::apply(appearance.mode(window.appearance()), cx);
}

/// The button that shows the choice and opens the others.
pub fn menu(cx: &App) -> impl IntoElement + use<> {
    let current = *cx.global::<Appearance>();
    Button::new("appearance")
        .ghost()
        .icon(current.icon())
        .label(current.name())
        .tooltip("Theme")
        .dropdown_caret(true)
        .dropdown_menu_with_anchor(Anchor::TopRight, |menu, _, cx| {
            let current = *cx.global::<Appearance>();
            Appearance::ALL
                .into_iter()
                .fold(menu.check_side(Side::Right), |menu, appearance| {
                    menu.item(
                        PopupMenuItem::new(appearance.name())
                            .icon(appearance.icon())
                            .checked(appearance == current)
                            .on_click(move |_, window, cx| choose(appearance, window, cx)),
                    )
                })
        })
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::light_system(Appearance::System, WindowAppearance::Light, ThemeMode::Light)]
    #[case::dark_system(Appearance::System, WindowAppearance::Dark, ThemeMode::Dark)]
    #[case::vibrant_system(Appearance::System, WindowAppearance::VibrantDark, ThemeMode::Dark)]
    #[case::forced_light(Appearance::Light, WindowAppearance::Dark, ThemeMode::Light)]
    #[case::forced_dark(Appearance::Dark, WindowAppearance::Light, ThemeMode::Dark)]
    fn mode_should_follow_the_system_unless_forced(
        #[case] appearance: Appearance,
        #[case] system: WindowAppearance,
        #[case] expected: ThemeMode,
    ) {
        assert_eq!(appearance.mode(system), expected);
    }
}
