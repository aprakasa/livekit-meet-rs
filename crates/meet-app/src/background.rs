//! The choice of what others see behind the user, before and in a meeting.

use std::path::Path;
use std::sync::Arc;
use std::{fs, io};

use gpui::{
    App, Div, Image, ImageFormat, InteractiveElement, ObjectFit, ParentElement,
    StatefulInteractiveElement, Styled, StyledImage, div, img, px,
};

use meet_rtc::Background;
use meet_ui::theme;

use crate::storage;

/// The name of the file that remembers the choice.
const FILE: &str = "background";

/// The last choice, or the real background if there is none that makes sense.
pub fn load() -> Background {
    storage::file(FILE).map_or_else(Background::default, |file| load_from(&file))
}

/// Keeps the choice for the next meeting.
pub fn remember(background: Background) {
    if let Some(file) = storage::file(FILE)
        && let Err(err) = save(background, &file)
    {
        log::warn!("could not remember the background: {err}");
    }
}

fn load_from(file: &Path) -> Background {
    let saved = fs::read_to_string(file).unwrap_or_default();
    Background::ALL
        .into_iter()
        .find(|background| background.name() == saved.trim())
        .unwrap_or_default()
}

fn save(background: Background, file: &Path) -> io::Result<()> {
    storage::write(file, background.name())
}

/// A tile for every background. Keeps the pictures, so that they are decoded once.
pub struct BackgroundTiles(Vec<(Background, Option<Arc<Image>>)>);

impl BackgroundTiles {
    pub fn new() -> Self {
        let picture = |background: Background| {
            let bytes = background.picture()?.to_vec();
            Some(Arc::new(Image::from_bytes(ImageFormat::Jpeg, bytes)))
        };
        Self(
            Background::ALL
                .map(|background| (background, picture(background)))
                .into(),
        )
    }

    pub fn render(
        &self,
        selected: Background,
        on_choose: impl Fn(Background, &mut App) + Clone + 'static,
        cx: &App,
    ) -> Div {
        let tiles: Vec<_> = self
            .0
            .iter()
            .map(|(background, picture)| {
                let background = *background;
                let on_choose = on_choose.clone();
                div()
                    .id(background.name())
                    .relative()
                    .w(px(90.))
                    .h(px(56.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .overflow_hidden()
                    .rounded(px(8.))
                    .border_2()
                    .border_color(if background == selected {
                        theme::accent(cx)
                    } else {
                        theme::border(cx)
                    })
                    .bg(theme::surface(cx))
                    .cursor_pointer()
                    .children(picture.clone().map(|picture| {
                        img(picture)
                            .absolute()
                            .size_full()
                            .object_fit(ObjectFit::Cover)
                    }))
                    .child(
                        div()
                            .relative()
                            .px(px(6.))
                            .py(px(2.))
                            .rounded(px(4.))
                            .bg(gpui::black().opacity(0.6))
                            .text_color(gpui::white())
                            .text_size(px(12.))
                            .child(background.name()),
                    )
                    .on_click(move |_, _, cx| on_choose(background, cx))
            })
            .collect();
        div().flex().flex_wrap().gap(px(8.)).children(tiles)
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::none(Background::None)]
    #[case::blur(Background::Blur)]
    #[case::desk(Background::Desk)]
    #[case::nature(Background::Nature)]
    fn load_should_return_what_was_saved(#[case] background: Background) -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("not-yet-there").join("background");
        save(background, &file)?;
        assert_eq!(load_from(&file), background);
        Ok(())
    }

    #[test]
    fn load_should_show_the_real_background_without_a_file() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("background");
        assert_eq!(load_from(&file), Background::None);
        Ok(())
    }

    #[test]
    fn load_should_show_the_real_background_after_an_unknown_choice() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("background");
        fs::write(&file, "Beach")?;
        assert_eq!(load_from(&file), Background::None);
        Ok(())
    }
}
