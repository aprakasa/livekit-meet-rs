//! LiveKit Meet's dark look.
#![expect(clippy::unreadable_literal, reason = "colours read best as RRGGBB")]

use gpui::{App, Hsla, rgb};
use gpui_component::{Theme, ThemeMode};

/// Behind everything.
#[must_use]
pub fn background() -> Hsla {
    rgb(0x111111).into()
}

/// Cards and tiles without video.
#[must_use]
pub fn surface() -> Hsla {
    rgb(0x1e1e1e).into()
}

/// Outlines and separators.
#[must_use]
pub fn border() -> Hsla {
    rgb(0x303030).into()
}

/// Regular text.
#[must_use]
pub fn text() -> Hsla {
    rgb(0xffffff).into()
}

/// Text of lesser importance.
#[must_use]
pub fn muted_text() -> Hsla {
    rgb(0xa0a0a0).into()
}

/// Buttons and the outline of whoever is speaking.
#[must_use]
pub fn accent() -> Hsla {
    rgb(0x1f8cf9).into()
}

/// LiveKit's coral, for links and the brand.
#[must_use]
pub fn brand() -> Hsla {
    rgb(0xff6352).into()
}

/// Errors, and whatever is off or being recorded.
#[must_use]
pub fn danger() -> Hsla {
    rgb(0xf91f31).into()
}

/// Applies the look to the `gpui-component` widgets.
pub fn apply(cx: &mut App) {
    Theme::change(ThemeMode::Dark, None, cx);
    Theme::update(cx, |theme| {
        theme.background = background();
        theme.border = border();
        theme.primary = accent();
        theme.primary_hover = accent().opacity(0.9);
        theme.primary_active = accent().opacity(0.8);
        theme.primary_foreground = text();
        theme.button_primary = theme.primary;
        theme.button_primary_hover = theme.primary_hover;
        theme.button_primary_active = theme.primary_active;
        theme.button_primary_foreground = theme.primary_foreground;
    });
}
