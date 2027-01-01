//! Screens and windows to share.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use livekit::webrtc::desktop_capturer::{
    CaptureError as DesktopError, DesktopCaptureSourceType, DesktopCapturer,
    DesktopCapturerOptions, DesktopFrame,
};
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::{Capture, CaptureError, PixelOrder, Ready, Sink, Ticker, spawn};

const FPS: u32 = 15;

/// What a [`ScreenSource`] shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScreenKind {
    /// A whole display.
    Screen,
    /// A single window.
    Window,
}

/// A screen or window that can be shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScreenSource {
    /// Whether it is a screen or a window.
    pub kind: ScreenKind,
    /// The system's handle, unique within its kind.
    pub id: u64,
    /// The name to show; never empty.
    pub title: String,
}

/// Screens first, then windows. Blocks while the system enumerates them.
///
/// Wayland does not tell apps what there is. The list then has one entry of
/// each kind, and the system asks which one to share when it starts.
#[must_use]
pub fn list_screens() -> Vec<ScreenSource> {
    if is_chosen_by_system() {
        return [
            (ScreenKind::Screen, "Choose a screen…"),
            (ScreenKind::Window, "Choose a window…"),
        ]
        .map(|(kind, title)| ScreenSource {
            kind,
            id: 0,
            title: title.to_owned(),
        })
        .into();
    }
    [ScreenKind::Screen, ScreenKind::Window]
        .into_iter()
        .flat_map(|kind| {
            let sources =
                capturer(kind).map_or_else(Vec::new, |capturer| capturer.get_source_list());
            sources.into_iter().enumerate().map(move |(index, source)| {
                let title = source.title();
                ScreenSource {
                    kind,
                    id: source.id(),
                    title: match kind {
                        ScreenKind::Screen if title.is_empty() => format!("Screen {}", index + 1),
                        _ => title,
                    },
                }
            })
        })
        .filter(|source| !source.title.is_empty())
        .collect()
}

/// Whether WebRTC captures through the desktop portal, decided as it does.
fn is_chosen_by_system() -> bool {
    cfg!(target_os = "linux")
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
        && std::env::var_os("XDG_SESSION_TYPE").is_some_and(|session| session == "wayland")
}

pub(crate) async fn start(
    source: ScreenSource,
    failures: mpsc::UnboundedSender<CaptureError>,
) -> Result<Capture, CaptureError> {
    spawn("meet-screen", true, failures, move |ready| {
        run(&source, ready)
    })
    .await
}

/// What the capturer's callback, which outlives a single iteration, works on.
enum Stage {
    WaitingForSize(Ready),
    Running(Sink),
    Failed,
}

fn run(source: &ScreenSource, ready: Ready) -> Result<(), CaptureError> {
    let mut capturer = capturer(source.kind).ok_or(CaptureError::ScreenUnavailable)?;
    let selected = capturer
        .get_source_list()
        .into_iter()
        // The portal's only entry is a placeholder with a new id every time.
        .find(|candidate| is_chosen_by_system() || candidate.id() == source.id)
        .ok_or(CaptureError::SourceGone)?;

    let stop = ready.stop.clone();
    let stage = Arc::new(Mutex::new(Stage::WaitingForSize(ready)));
    capturer.start_capture(Some(selected), {
        let stage = stage.clone();
        move |result| on_frame(&mut stage.lock(), result)
    });

    let mut ticker = Ticker::new(FPS);
    while !stop.load(Ordering::Relaxed) {
        capturer.capture_frame();
        if matches!(*stage.lock(), Stage::Failed) {
            return Err(CaptureError::SourceGone);
        }
        ticker.wait();
    }
    Ok(())
}

fn on_frame(stage: &mut Stage, result: Result<DesktopFrame, DesktopError>) {
    let frame = match result {
        Ok(frame) => frame,
        // For example while the window is minimised.
        Err(DesktopError::Temporary) => return,
        Err(DesktopError::Permanent) => {
            *stage = Stage::Failed;
            return;
        }
    };
    let (width, height) = (
        frame.width().cast_unsigned(),
        frame.height().cast_unsigned(),
    );
    if width == 0 || height == 0 {
        return;
    }
    *stage = match std::mem::replace(stage, Stage::Failed) {
        Stage::WaitingForSize(ready) => Stage::Running(ready.start(width, height)),
        other => other,
    };
    if let Stage::Running(sink) = stage {
        sink.push(
            frame.data(),
            PixelOrder::Bgra,
            frame.stride(),
            width,
            height,
        );
    }
}

fn capturer(kind: ScreenKind) -> Option<DesktopCapturer> {
    let mut options = DesktopCapturerOptions::new(match kind {
        ScreenKind::Screen => DesktopCaptureSourceType::Screen,
        ScreenKind::Window => DesktopCaptureSourceType::Window,
    });
    options.set_include_cursor(true);
    DesktopCapturer::new(options)
}
