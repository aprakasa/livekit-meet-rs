//! The application menu, with the items that macOS apps usually have.

use gpui::{App, KeyBinding, Menu, MenuItem, PromptLevel, SystemMenuType, actions};

actions!(app, [About, Hide, HideOthers, ShowAll, Quit]);

/// Adds the menu and its shortcuts.
pub fn init(cx: &mut App) {
    cx.on_action(|_: &About, cx| show_about(cx));
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    // Screens say goodbye in `on_app_quit`, as when the last window closes.
    cx.on_action(|_: &Quit, cx| cx.quit());
    // The menu shows the shortcuts that are bound by the time it is set.
    cx.bind_keys(key_bindings());
    cx.set_menus([Menu::new("LiveKit Meet").items([
        MenuItem::action("About LiveKit Meet", About),
        MenuItem::separator(),
        MenuItem::os_submenu("Services", SystemMenuType::Services),
        MenuItem::action("Hide LiveKit Meet", Hide),
        MenuItem::action("Hide Others", HideOthers),
        MenuItem::action("Show All", ShowAll),
        MenuItem::separator(),
        MenuItem::action("Quit LiveKit Meet", Quit),
    ])]);
}

/// Without a context, so that they work on every screen and while typing.
fn key_bindings() -> [KeyBinding; 3] {
    [
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("alt-cmd-h", HideOthers, None),
        KeyBinding::new("cmd-q", Quit, None),
    ]
}

fn show_about(cx: &mut App) {
    // The window is still busy with the action that leads here.
    cx.defer(|cx| {
        let window = cx
            .active_window()
            .or_else(|| cx.windows().into_iter().next());
        let Some(window) = window else { return };
        let shown = window.update(cx, |_, window, cx| {
            let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
            // There is only one answer, so nobody waits for it.
            drop(window.prompt(
                PromptLevel::Info,
                "LiveKit Meet",
                Some(version),
                &["OK"],
                cx,
            ));
        });
        if let Err(err) = shown {
            log::warn!("could not show the version: {err}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// GPUI panics on a shortcut it cannot parse.
    #[test]
    fn key_bindings_should_parse() {
        assert!(
            key_bindings()
                .iter()
                .all(|binding| binding.keystrokes().len() == 1)
        );
    }
}
