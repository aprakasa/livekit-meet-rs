//! LiveKit Meet's look, light or dark.
#![expect(clippy::unreadable_literal, reason = "colours read best as RRGGBB")]

use gpui::{App, Hsla, rgb};
use gpui_component::{ActiveTheme, Theme, ThemeMode};

/// Behind everything.
#[must_use]
pub fn background(cx: &App) -> Hsla {
    pick(cx, 0xf4f4f5, 0x111111)
}

/// Cards and tiles without video.
#[must_use]
pub fn surface(cx: &App) -> Hsla {
    pick(cx, 0xffffff, 0x1e1e1e)
}

/// Outlines and separators.
#[must_use]
pub fn border(cx: &App) -> Hsla {
    pick(cx, 0xd9d9de, 0x303030)
}

/// Regular text.
#[must_use]
pub fn text(cx: &App) -> Hsla {
    pick(cx, 0x171717, 0xffffff)
}

/// Text of lesser importance.
#[must_use]
pub fn muted_text(cx: &App) -> Hsla {
    pick(cx, 0x63636b, 0xa0a0a0)
}

/// Buttons and the outline of whoever is speaking.
#[must_use]
pub fn accent(cx: &App) -> Hsla {
    pick(cx, 0x0b72d9, 0x1f8cf9)
}

/// LiveKit's coral, for links and the brand.
#[must_use]
pub fn brand(cx: &App) -> Hsla {
    pick(cx, 0xe8402d, 0xff6352)
}

/// Errors, and whatever is off or being recorded.
#[must_use]
pub fn danger(cx: &App) -> Hsla {
    pick(cx, 0xd3122a, 0xf91f31)
}

/// Like [`danger`], on the dark labels that lie over videos in either mode.
#[must_use]
pub fn danger_on_video() -> Hsla {
    rgb(0xff6b6b).into()
}

/// Like [`warning`], on the dark labels that lie over videos in either mode.
#[must_use]
pub fn warning_on_video() -> Hsla {
    rgb(0xffd43b).into()
}

/// What works, but not well.
#[must_use]
pub fn warning(cx: &App) -> Hsla {
    pick(cx, 0xb45309, 0xffff00)
}

fn pick(cx: &App, light: u32, dark: u32) -> Hsla {
    rgb(if cx.theme().is_dark() { dark } else { light }).into()
}

/// Applies the look to the whole app, including the `gpui-component` widgets.
pub fn apply(mode: ThemeMode, cx: &mut App) {
    Theme::change(mode, None, cx);
    let (background, border, accent) = (background(cx), border(cx), accent(cx));
    Theme::update(cx, |theme| {
        theme.background = background;
        theme.border = border;
        theme.primary = accent;
        theme.primary_hover = accent.opacity(0.9);
        theme.primary_active = accent.opacity(0.8);
        theme.primary_foreground = gpui::white();
        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
        theme.button_primary_foreground = theme.primary_foreground;
    });
}
