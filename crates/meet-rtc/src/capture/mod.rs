//! Local video sources. Each capture runs on its own thread, as the platform
//! APIs block and their handles must stay on one thread.

pub mod camera;
pub mod screen;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::prelude::*;
use livekit::webrtc::video_source::native::NativeVideoSource;
use livekit::webrtc::video_source::{RtcVideoSource, VideoResolution};
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

use crate::background::BackgroundError;
use crate::recorder::RecorderError;

/// Why a camera or screen could not be captured.
#[derive(Debug, thiserror::Error)]
pub enum CaptureError {
    #[error("camera: {0}")]
    Camera(#[from] nokhwa::NokhwaError),
    #[error("the camera does not respond")]
    NoResponse,
    #[error("screen sharing is not available on this system")]
    ScreenUnavailable,
    #[error("the shared screen or window is gone")]
    SourceGone,
    #[error("background: {0}")]
    Background(#[from] BackgroundError),
    #[error("microphone: {0}")]
    Microphone(#[from] RecorderError),
    #[error("the capture stopped unexpectedly")]
    Stopped,
}

/// A running capture; dropping it stops the thread.
pub struct Capture {
    pub source: RtcVideoSource,
    pub resolution: VideoResolution,
    _stop: StopOnDrop,
}

struct StopOnDrop(Arc<AtomicBool>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Handed to a capture thread to deliver its frames.
struct Sink {
    source: NativeVideoSource,
    stop: Arc<AtomicBool>,
}

#[derive(Clone, Copy)]
enum PixelOrder {
    Rgba,
    Bgra,
}

impl Sink {
    fn is_stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    /// `stride` is the length of a row in bytes, including any padding.
    fn push(&self, pixels: &[u8], order: PixelOrder, stride: u32, width: u32, height: u32) {
        let mut buffer = I420Buffer::new(width, height);
        let (stride_y, stride_u, stride_v) = buffer.strides();
        let (y, u, v) = buffer.data_mut();
        // libyuv names formats by register order, the reverse of memory order.
        let convert = match order {
            PixelOrder::Rgba => yuv_helper::abgr_to_i420,
            PixelOrder::Bgra => yuv_helper::argb_to_i420,
        };
        convert(
            pixels,
            stride,
            y,
            stride_y,
            u,
            stride_u,
            v,
            stride_v,
            width.cast_signed(),
            height.cast_signed(),
        );
        // Without a timestamp, the source stamps the frame with the current time.
        let frame = VideoFrame::new(VideoRotation::VideoRotation0, buffer);
        self.source.capture_frame(&frame);
    }
}

/// Starts `run` on a new thread and waits until it reports its resolution
/// through the first argument. Errors after that go to `failures`. Dropping the
/// future before then stops the thread, too.
async fn spawn<F>(
    name: &str,
    is_screencast: bool,
    failures: mpsc::UnboundedSender<CaptureError>,
    run: F,
) -> Result<Capture, CaptureError>
where
    F: FnOnce(Ready) -> Result<(), CaptureError> + Send + 'static,
{
    let stop = Arc::new(AtomicBool::new(false));
    let (tx, rx) = oneshot::channel();
    let ready = Ready {
        tx: Some(tx),
        stop: stop.clone(),
        is_screencast,
    };
    let (error_tx, error_rx) = oneshot::channel();
    let thread_stop = stop.clone();
    let runtime = Handle::current();
    thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            // The video source spawns a task of its own when it is created.
            let _context = runtime.enter();
            if let Err(err) = run(ready) {
                // Nobody waits on `error_rx` any more once the capture is running.
                if let Err(err) = error_tx.send(err)
                    && !thread_stop.load(Ordering::Relaxed)
                {
                    let _ = failures.send(err);
                }
            }
        })
        .map_err(|_| CaptureError::Stopped)?;

    let stop = StopOnDrop(stop);
    match rx.await {
        Ok((source, resolution)) => {
            drop(error_rx);
            Ok(Capture {
                source: RtcVideoSource::Native(source),
                resolution,
                _stop: stop,
            })
        }
        Err(_) => Err(error_rx.await.unwrap_or(CaptureError::Stopped)),
    }
}

/// Stands in for a slow camera: opens when told and then sends nothing. Like a
/// real one, it does not notice before then that nobody wants it any more.
#[cfg(test)]
pub async fn start_when_told(
    opening: mpsc::UnboundedSender<()>,
    told: Arc<parking_lot::Mutex<std::sync::mpsc::Receiver<()>>>,
    released: mpsc::UnboundedSender<()>,
    failures: mpsc::UnboundedSender<CaptureError>,
) -> Result<Capture, CaptureError> {
    spawn("test-camera", false, failures, move |ready| {
        let _ = opening.send(());
        let _ = told.lock().recv();
        // WebRTC aborts if it has to scale down something much smaller.
        let sink = ready.start(64, 64);
        while !sink.is_stopped() {
            thread::sleep(Duration::from_millis(5));
        }
        let _ = released.send(());
        Ok(())
    })
    .await
}

struct Ready {
    tx: Option<oneshot::Sender<(NativeVideoSource, VideoResolution)>>,
    stop: Arc<AtomicBool>,
    is_screencast: bool,
}

impl Ready {
    /// Announces that frames of this size are about to follow.
    fn start(mut self, width: u32, height: u32) -> Sink {
        let resolution = VideoResolution { width, height };
        let source = NativeVideoSource::new(resolution.clone(), self.is_screencast);
        if let Some(tx) = self.tx.take() {
            let _ = tx.send((source.clone(), resolution));
        }
        Sink {
            source,
            stop: self.stop.clone(),
        }
    }
}

/// Paces a capture loop, without bursts to catch up after a delay.
struct Ticker {
    interval: Duration,
    next: Instant,
}

impl Ticker {
    fn new(fps: u32) -> Self {
        Self {
            interval: Duration::from_secs(1) / fps,
            next: Instant::now(),
        }
    }

    fn wait(&mut self) {
        let now = Instant::now();
        if self.next > now {
            thread::sleep(self.next - now);
        }
        self.next = self.next.max(now) + self.interval;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATIENCE: Duration = Duration::from_secs(5);

    /// Runs until it is stopped, and says so.
    fn run_until_stopped(stop: &AtomicBool, stopped: &mpsc::UnboundedSender<()>) {
        while !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(5));
        }
        let _ = stopped.send(());
    }

    #[tokio::test]
    async fn spawn_should_stop_the_thread_when_it_is_cancelled() {
        let (failures, _failures) = mpsc::unbounded_channel();
        let (tx, mut stopped) = mpsc::unbounded_channel();
        let starting = spawn("test", true, failures, move |ready| {
            run_until_stopped(&ready.stop, &tx);
            Ok(())
        });
        let waited = tokio::time::timeout(Duration::from_millis(50), starting).await;
        assert!(waited.is_err(), "it never became ready");
        let stopped = tokio::time::timeout(PATIENCE, stopped.recv()).await;
        assert_eq!(stopped, Ok(Some(())));
    }

    #[tokio::test]
    async fn dropping_a_capture_should_stop_the_thread() {
        let (failures, _failures) = mpsc::unbounded_channel();
        let (tx, mut stopped) = mpsc::unbounded_channel();
        let capture = spawn("test", true, failures, move |ready| {
            let sink = ready.start(2, 2);
            run_until_stopped(&sink.stop, &tx);
            Ok(())
        })
        .await
        .unwrap();
        drop(capture);
        let stopped = tokio::time::timeout(PATIENCE, stopped.recv()).await;
        assert_eq!(stopped, Ok(Some(())));
    }

    #[tokio::test]
    async fn spawn_should_report_why_it_could_not_start() {
        let (failures, _failures) = mpsc::unbounded_channel();
        let result = spawn("test", true, failures, |_| Err(CaptureError::SourceGone)).await;
        assert!(matches!(result, Err(CaptureError::SourceGone)));
    }
}
