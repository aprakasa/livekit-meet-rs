//! Shows users their own camera before they join.

use gpui::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, SharedString, Styled, Task,
    Window, div, px,
};
use gpui_component::{Icon, Sizable};
use gpui_kit_assets::IconName;
use tokio::runtime::Handle;

use meet_rtc::{Background, CameraPreview, CameraSource, PreviewEvent};
use meet_ui::{VideoFit, VideoView, theme};

/// Sixteen by nine within the card.
const HEIGHT: f32 = 220.;

enum Picture {
    Off,
    Starting,
    Live(Entity<VideoView>),
    Failed(SharedString),
}

pub struct Preview {
    runtime: Handle,
    picture: Picture,
    /// Keeps the camera open and listens to it.
    camera: Option<(CameraPreview, Task<()>)>,
}

impl Preview {
    pub fn new(runtime: Handle) -> Self {
        Self {
            runtime,
            picture: Picture::Off,
            camera: None,
        }
    }

    /// Releases the current camera and opens this one, if any.
    pub fn show(
        &mut self,
        source: Option<CameraSource>,
        background: Background,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.camera = None;
        self.picture = Picture::Off;
        if let Some(source) = source {
            let (camera, mut events) = CameraPreview::start(&self.runtime, source, background);
            self.picture = Picture::Starting;
            let listening = cx.spawn_in(window, async move |this, cx| {
                while let Some(event) = events.recv().await {
                    let shown = this.update_in(cx, |this, window, cx| {
                        this.picture = match event {
                            PreviewEvent::Started(feed) => Picture::Live(
                                cx.new(|cx| VideoView::new(feed, VideoFit::Cover, window, cx)),
                            ),
                            PreviewEvent::Failed(message) => Picture::Failed(message.into()),
                        };
                        cx.notify();
                    });
                    if shown.is_err() {
                        break;
                    }
                }
            });
            self.camera = Some((camera, listening));
        }
        cx.notify();
    }

    pub fn set_background(&self, background: Background) {
        if let Some((camera, _)) = &self.camera {
            camera.set_background(background);
        }
    }
}

impl Render for Preview {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.picture {
            Picture::Off => Icon::new(IconName::VideoOff).large().into_any_element(),
            Picture::Starting => Icon::new(IconName::LoaderCircle).large().into_any_element(),
            Picture::Live(video) => video.clone().into_any_element(),
            Picture::Failed(message) => div()
                .p(px(16.))
                .text_size(px(14.))
                .text_center()
                .child(message.clone())
                .into_any_element(),
        };
        div()
            .w_full()
            .h(px(HEIGHT))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.))
            .overflow_hidden()
            .bg(theme::background(cx))
            .text_color(theme::muted_text(cx))
            .child(content)
    }
}
