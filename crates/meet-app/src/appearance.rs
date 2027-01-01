//! Whether the app is light, dark, or like the rest of the system.

use std::path::{Path, PathBuf};
use std::{fs, io};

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

    /// The last choice, or the default if there is none that makes sense.
    fn load(file: &Path) -> Self {
        let saved = fs::read_to_string(file).unwrap_or_default();
        Self::ALL
            .into_iter()
            .find(|appearance| appearance.name() == saved.trim())
            .unwrap_or_default()
    }

    fn save(self, file: &Path) -> io::Result<()> {
        if let Some(folder) = file.parent() {
            fs::create_dir_all(folder)?;
        }
        fs::write(file, self.name())
    }
}

/// Where the choice outlives the app.
fn file() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("livekit-meet").join("appearance"))
}

/// Applies the last choice, and keeps up when the system's appearance changes.
pub fn init(window: &mut Window, cx: &mut App) {
    let appearance = file().map_or_else(Appearance::default, |file| Appearance::load(&file));
    set(appearance, window, cx);
    window.observe_window_appearance(apply).detach();
}

fn choose(appearance: Appearance, window: &mut Window, cx: &mut App) {
    set(appearance, window, cx);
    if let Some(file) = file()
        && let Err(err) = appearance.save(&file)
    {
        log::warn!("could not remember the appearance: {err}");
    }
}

fn set(appearance: Appearance, window: &mut Window, cx: &mut App) {
    cx.set_global(appearance);
    // This recolours the title bar on macOS only.
    cx.set_window_appearance(appearance.forced());
    apply(window, cx);
}

fn apply(window: &mut Window, cx: &mut App) {
    let appearance = *cx.global::<Appearance>();
    let mode = appearance.mode(window.appearance());
    theme::apply(mode, cx);
    #[cfg(windows)]
    if let Err(err) = crate::title_bar::set_dark(window, mode.is_dark()) {
        log::warn!("could not recolour the title bar: {err}");
    }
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

    #[rstest]
    #[case::system(Appearance::System)]
    #[case::light(Appearance::Light)]
    #[case::dark(Appearance::Dark)]
    fn load_should_return_what_was_saved(#[case] appearance: Appearance) -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("not-yet-there").join("appearance");
        appearance.save(&file)?;
        assert_eq!(Appearance::load(&file), appearance);
        Ok(())
    }

    #[test]
    fn load_should_follow_the_system_without_a_file() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("appearance");
        assert_eq!(Appearance::load(&file), Appearance::System);
        Ok(())
    }

    #[test]
    fn load_should_follow_the_system_after_an_unknown_choice() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("appearance");
        fs::write(&file, "Sepia")?;
        assert_eq!(Appearance::load(&file), Appearance::System);
        Ok(())
    }
}
