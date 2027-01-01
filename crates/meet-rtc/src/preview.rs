//! The user's camera before they join. Nothing of it leaves the machine.

use std::sync::Arc;

use livekit::prelude::LocalVideoTrack;
use parking_lot::Mutex;
use tokio::runtime::Handle;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;

use crate::background::{Background, SharedBackground};
use crate::capture::camera::{self, CameraSource};
use crate::capture::{Capture, CaptureError};
use crate::video::VideoFeed;

/// What becomes of a [`CameraPreview`].
#[derive(Clone, Debug)]
pub enum PreviewEvent {
    /// The camera is open, and this is its picture, as in a mirror.
    Started(VideoFeed),
    /// The camera could not be opened, or has stopped since. The message is fit
    /// for the user.
    Failed(String),
}

/// A camera that only its user sees.
///
/// Dropping it releases the camera, even while that is still being opened. A
/// meeting or preview that is started right afterwards waits for the release.
pub struct CameraPreview {
    background: SharedBackground,
    task: AbortHandle,
}

impl CameraPreview {
    /// Starts opening the camera. The receiver works on any async executor.
    #[must_use]
    pub fn start(
        runtime: &Handle,
        source: CameraSource,
        background: Background,
    ) -> (Self, UnboundedReceiver<PreviewEvent>) {
        Self::start_with(runtime, background, |background, failures| {
            camera::start(source, background, failures)
        })
    }

    fn start_with<F>(
        runtime: &Handle,
        background: Background,
        open: impl FnOnce(SharedBackground, UnboundedSender<CaptureError>) -> F,
    ) -> (Self, UnboundedReceiver<PreviewEvent>)
    where
        F: Future<Output = Result<Capture, CaptureError>> + Send + 'static,
    {
        let background = Arc::new(Mutex::new(background));
        let (events, event_rx) = unbounded_channel();
        let (failures, failure_rx) = unbounded_channel();
        let starting = open(background.clone(), failures);
        let task = runtime.spawn(run(starting, failure_rx, events));
        let preview = Self {
            background,
            task: task.abort_handle(),
        };
        (preview, event_rx)
    }

    /// Changes what the camera shows behind the user.
    pub fn set_background(&self, background: Background) {
        *self.background.lock() = background;
    }
}

impl Drop for CameraPreview {
    fn drop(&mut self) {
        // The task owns the capture, which stops with it.
        self.task.abort();
    }
}

async fn run(
    starting: impl Future<Output = Result<Capture, CaptureError>>,
    mut failures: UnboundedReceiver<CaptureError>,
    events: UnboundedSender<PreviewEvent>,
) {
    let failure = match starting.await {
        Ok(capture) => {
            let track = LocalVideoTrack::create_video_track("preview", capture.source.clone());
            let feed = VideoFeed::new(track.rtc_track(), true);
            let _ = events.send(PreviewEvent::Started(feed));
            failures.recv().await
        }
        Err(err) => Some(err),
    };
    if let Some(err) = failure {
        log::warn!("preview: {err}");
        let message = format!("The camera is not available: {err}");
        let _ = events.send(PreviewEvent::Failed(message));
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use crate::capture::start_when_told;
    use crate::video::BgraFrame;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(10);

    async fn started(events: &mut UnboundedReceiver<PreviewEvent>) -> VideoFeed {
        match timeout(PATIENCE, events.recv()).await.unwrap() {
            Some(PreviewEvent::Started(feed)) => feed,
            other => panic!("{other:?}"),
        }
    }

    async fn next_frame(feed: &VideoFeed) -> BgraFrame {
        let mut frames = feed.frames();
        let search = async {
            loop {
                if let Some(frame) = feed.take_frame() {
                    return frame;
                }
                frames.changed().await.unwrap();
            }
        };
        timeout(PATIENCE, search).await.unwrap()
    }

    fn is_pixel(frame: &BgraFrame, (x, y): (u32, u32), is_it: impl Fn(u8) -> bool) -> bool {
        let pixel = &frame.data.as_chunks::<4>().0[(y * frame.width + x) as usize];
        pixel[..3].iter().all(|channel| is_it(*channel))
    }

    /// The pattern's first bar is light grey, and on the right in a mirror.
    fn shows_mirrored_pattern(frame: &BgraFrame) -> bool {
        let position = (frame.width - frame.width / 14, frame.height / 2);
        is_pixel(frame, position, |channel| channel.abs_diff(191) < 30)
    }

    /// The road of this background is far darker than the pattern.
    fn shows_nature(frame: &BgraFrame) -> bool {
        let position = (frame.width / 2, frame.height - 8);
        is_pixel(frame, position, |channel| channel < 80)
    }

    #[tokio::test]
    async fn preview_should_show_the_camera_as_in_a_mirror() {
        let source = CameraSource::TestPattern;
        let (_preview, mut events) =
            CameraPreview::start(&Handle::current(), source, Background::None);
        let feed = started(&mut events).await;
        // A line sweeps across the pattern.
        let search = async { while !shows_mirrored_pattern(&next_frame(&feed).await) {} };
        timeout(PATIENCE, search).await.unwrap();
    }

    #[tokio::test]
    async fn preview_should_have_the_background_from_the_first_frame_on() {
        let source = CameraSource::TestPattern;
        let (_preview, mut events) =
            CameraPreview::start(&Handle::current(), source, Background::Nature);
        let feed = started(&mut events).await;
        assert!(shows_nature(&next_frame(&feed).await));
    }

    #[tokio::test]
    async fn set_background_should_change_the_running_preview() {
        let source = CameraSource::TestPattern;
        let (preview, mut events) =
            CameraPreview::start(&Handle::current(), source, Background::None);
        let feed = started(&mut events).await;
        preview.set_background(Background::Nature);
        let search = async { while !shows_nature(&next_frame(&feed).await) {} };
        timeout(PATIENCE, search).await.unwrap();
    }

    #[tokio::test]
    async fn preview_should_tell_why_there_is_no_picture() {
        let (_preview, mut events) =
            CameraPreview::start_with(&Handle::current(), Background::None, |_, _| async {
                Err(CaptureError::NoResponse)
            });
        let event = timeout(PATIENCE, events.recv()).await.unwrap();
        let Some(PreviewEvent::Failed(message)) = event else {
            panic!("{event:?}");
        };
        assert_eq!(
            message,
            "The camera is not available: the camera does not respond"
        );
    }

    /// A preview whose camera opens when told, and ways to watch that.
    struct SlowPreview {
        preview: CameraPreview,
        events: UnboundedReceiver<PreviewEvent>,
        open: std::sync::mpsc::Sender<()>,
        released: UnboundedReceiver<()>,
    }

    impl SlowPreview {
        /// Returns while the camera is still opening.
        async fn start() -> Self {
            let (begin, mut opening) = unbounded_channel();
            let (open, told) = std::sync::mpsc::channel();
            let (release, released) = unbounded_channel();
            let told = Arc::new(Mutex::new(told));
            let (preview, events) =
                CameraPreview::start_with(&Handle::current(), Background::None, |_, failures| {
                    start_when_told(begin, told, release, failures)
                });
            timeout(PATIENCE, opening.recv()).await.unwrap();
            Self {
                preview,
                events,
                open,
                released,
            }
        }
    }

    #[tokio::test]
    async fn dropping_a_preview_should_release_the_camera() {
        let mut slow = SlowPreview::start().await;
        slow.open.send(()).unwrap();
        started(&mut slow.events).await;
        drop(slow.preview);
        let released = timeout(PATIENCE, slow.released.recv()).await;
        assert_eq!(released, Ok(Some(())));
    }

    #[tokio::test]
    async fn dropping_a_preview_should_cancel_the_opening_camera() {
        let mut slow = SlowPreview::start().await;
        drop(slow.preview);
        slow.open.send(()).unwrap();
        let released = timeout(PATIENCE, slow.released.recv()).await;
        assert_eq!(released, Ok(Some(())));
        assert!(slow.events.recv().await.is_none(), "it still started");
    }
}
