//! Moving pictures.

use std::sync::Arc;

use gpui::{
    Context, IntoElement, ObjectFit, ParentElement, Render, RenderImage, Styled, StyledImage, Task,
    Window, canvas, div, img,
};
use image::{Frame, RgbaImage};
use smallvec::smallvec;

use meet_rtc::{BgraFrame, VideoFeed};

/// How a picture adapts to a view of another shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoFit {
    /// Fills the view and crops what sticks out, as suits faces.
    Cover,
    /// Shows everything, with bars at the sides, as suits screens.
    Contain,
}

impl From<VideoFit> for ObjectFit {
    fn from(fit: VideoFit) -> Self {
        match fit {
            VideoFit::Cover => Self::Cover,
            VideoFit::Contain => Self::Contain,
        }
    }
}

/// Shows a [`VideoFeed`], filling its parent.
///
/// It is a view of its own so that a new frame repaints this view, not the room.
pub struct VideoView {
    feed: VideoFeed,
    fit: VideoFit,
    image: Option<Arc<RenderImage>>,
    _frames: Task<()>,
}

impl VideoView {
    /// Starts showing `feed`, and stops once the view is released.
    pub fn new(
        feed: VideoFeed,
        fit: VideoFit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut frames = feed.frames();
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                let shown = this.update_in(cx, Self::show_latest);
                if shown.is_err() || frames.changed().await.is_err() {
                    break;
                }
            }
        });
        // Images stay in GPU memory until they are dropped explicitly.
        cx.on_release_in(window, |this, window, _| {
            if let Some(image) = this.image.take() {
                let _ = window.drop_image(image);
            }
        })
        .detach();
        Self {
            feed,
            fit,
            image: None,
            _frames: task,
        }
    }

    fn show_latest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(image) = self.feed.take_frame().and_then(into_image) else {
            return;
        };
        if let Some(previous) = self.image.replace(Arc::new(image)) {
            let _ = window.drop_image(previous);
        }
        cx.notify();
    }
}

/// GPUI keeps its images in BGRA order, whatever the type says.
fn into_image(frame: BgraFrame) -> Option<RenderImage> {
    let buffer = RgbaImage::from_raw(frame.width, frame.height, frame.data)?;
    Some(RenderImage::new(smallvec![Frame::new(buffer)]))
}

impl Render for VideoView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let feed = self.feed.clone();
        let measure = canvas(
            move |bounds, window, _| {
                let size = bounds.size.scale(window.scale_factor());
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a view is never negative nor larger than 2^32 pixels"
                )]
                feed.set_display_size(size.width.0 as u32, size.height.0 as u32);
            },
            |_, (), _, _| {},
        );
        div()
            .relative()
            .size_full()
            .child(measure.absolute().size_full())
            .children(
                self.image
                    .clone()
                    .map(|image| img(image).size_full().object_fit(self.fit.into())),
            )
    }
}
