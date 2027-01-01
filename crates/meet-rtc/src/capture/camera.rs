//! The user's camera, or a test pattern in its place.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use nokhwa::Camera;
use nokhwa::pixel_format::RgbAFormat;
use nokhwa::utils::{
    ApiBackend, CameraFormat, CameraIndex, CameraInfo, FrameFormat, RequestedFormat,
    RequestedFormatType, Resolution,
};
use parking_lot::{Mutex, MutexGuard};
use tokio::sync::mpsc;
use tokio::time::timeout;

use super::{Capture, CaptureError, PixelOrder, Sink, Ticker, spawn};

use crate::background::{Compositor, SharedBackground};

const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const FPS: u32 = 30;
/// Far more than a working camera needs, even if it tries all formats.
const OPENING_TIMEOUT: Duration = Duration::from_secs(30);
const TURN_INTERVAL: Duration = Duration::from_millis(50);
/// Longer than cameras take to adjust to the light.
const BLACK_PATIENCE: Duration = Duration::from_secs(1);
/// The brightest a colour gets in a picture that counts as black.
const BLACK: u8 = 8;

/// Held from before a camera is opened until it is released. Many systems allow
/// only one user at a time. It is one lock for all cameras, because on Windows
/// nokhwa shuts Media Foundation down with the last camera in use, even while
/// another one is being opened.
static IN_USE: Mutex<()> = Mutex::new(());

/// Something that can be published as the user's camera.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CameraSource {
    /// A real camera.
    Device {
        /// Selects it in the system, also after other cameras have come or gone.
        index: CameraIndex,
        /// The system's name for it.
        name: String,
    },
    /// A moving test picture, for machines without a camera.
    TestPattern,
}

impl CameraSource {
    /// The name to show in a list of cameras.
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::Device { name, .. } => name,
            Self::TestPattern => "Test pattern",
        }
    }
}

/// The cameras of this machine, and the test pattern last, or `None` if the
/// system cannot tell right now. Blocks for as long as the system takes to
/// enumerate its devices and, on macOS, until the user has answered whether the
/// app may use them.
#[must_use]
pub fn list_cameras() -> Option<Vec<CameraSource>> {
    let devices = if ask_permission() {
        nokhwa::query(ApiBackend::Auto)
            .inspect_err(|err| log::warn!("could not list cameras: {err}"))
            .ok()?
    } else {
        log::warn!("the user does not allow access to cameras");
        Vec::new()
    };
    let cameras = devices
        .iter()
        .map(|device| CameraSource::Device {
            index: lasting_index(device),
            name: device.human_name(),
        })
        .chain([CameraSource::TestPattern])
        .collect();
    Some(cameras)
}

/// Positions in the list shift when a camera is unplugged, and would then open
/// another one. Windows and macOS have an id for each device instead; on Linux,
/// the index is the number of the device file, which stays.
fn lasting_index(device: &CameraInfo) -> CameraIndex {
    let id = device.misc();
    if id.is_empty() {
        device.index().clone()
    } else {
        CameraIndex::String(id)
    }
}

/// Only macOS asks; elsewhere, the answer is yes. It remembers the answer.
fn ask_permission() -> bool {
    let (answer, answered) = std::sync::mpsc::channel();
    nokhwa::nokhwa_initialize(move |is_allowed| {
        let _ = answer.send(is_allowed);
    });
    answered.recv().unwrap_or(false)
}

/// Waits until no camera is in use. Returns `None` if stopped before.
fn wait_for_turn<'a>(in_use: &'a Mutex<()>, stop: &AtomicBool) -> Option<MutexGuard<'a, ()>> {
    while !stop.load(Ordering::Relaxed) {
        if let Some(turn) = in_use.try_lock_for(TURN_INTERVAL) {
            return Some(turn);
        }
    }
    None
}

/// Notices a camera that has sent nothing but black since it was opened. A webcam
/// that had just been plugged in did so until it was opened again.
struct BlackStart {
    /// Unset once there was a picture, or the camera got its second chance.
    opened: Option<Instant>,
}

impl BlackStart {
    fn new(opened: Instant) -> Self {
        Self {
            opened: Some(opened),
        }
    }

    /// Whether to open the camera again. Says so only once, as the lens may
    /// simply be covered.
    fn needs_reopening(&mut self, rgba: &[u8], now: Instant) -> bool {
        let Some(opened) = self.opened else {
            return false;
        };
        let is_black = rgba
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel[..3].iter().all(|&colour| colour <= BLACK));
        let is_stuck = is_black && now.duration_since(opened) >= BLACK_PATIENCE;
        if !is_black || is_stuck {
            self.opened = None;
        }
        is_stuck
    }
}

/// Dropping the future cancels the start. The thread may notice only once the
/// system has opened the camera; the next start waits for that.
pub(crate) async fn start(
    source: CameraSource,
    background: SharedBackground,
    failures: mpsc::UnboundedSender<CaptureError>,
) -> Result<Capture, CaptureError> {
    let starting = spawn("meet-camera", false, failures, move |ready| match source {
        CameraSource::Device { index, .. } => {
            // Declared first, as the camera has to be released before the next turn.
            let Some(_turn) = wait_for_turn(&IN_USE, &ready.stop) else {
                return Err(CaptureError::Stopped);
            };
            let mut camera = open(&index, &ready.stop)?;
            let resolution = camera.resolution();
            let sink = ready.start(resolution.width(), resolution.height());
            let mut compositor = Compositor::default();
            let (mut frames, opened) = (0_u32, Instant::now());
            let mut black_start = BlackStart::new(opened);
            while !sink.is_stopped() {
                let mut image = camera.frame()?.decode_image::<RgbAFormat>()?;
                if black_start.needs_reopening(&image, Instant::now()) {
                    log::warn!("the camera sends only black, so it is opened again");
                    // Has to be released first.
                    drop(camera);
                    camera = open(&index, &sink.stop)?;
                    continue;
                }
                let (width, height) = image.dimensions();
                let choice = *background.lock();
                compositor.apply(choice, &mut image, (width, height))?;
                sink.push(&image, PixelOrder::Rgba, width * 4, width, height);
                frames += 1;
            }
            camera.stop_stream()?;
            drop(camera);
            let seconds = opened.elapsed().as_secs_f32();
            log::info!("camera released after {frames} frames in {seconds:.1} s");
            Ok(())
        }
        CameraSource::TestPattern => run_test_pattern(&ready.start(WIDTH, HEIGHT), &background),
    });
    timeout(OPENING_TIMEOUT, starting)
        .await
        .unwrap_or(Err(CaptureError::NoResponse))
}

/// Opens the camera near 720p30. Which pixel formats a camera offers varies,
/// so each is tried before settling for whatever it does best.
fn open(index: &CameraIndex, stop: &AtomicBool) -> Result<Camera, CaptureError> {
    let preferred = [FrameFormat::NV12, FrameFormat::MJPEG, FrameFormat::YUYV]
        .map(|format| {
            let resolution = Resolution::new(WIDTH, HEIGHT);
            RequestedFormatType::Closest(CameraFormat::new(resolution, format, FPS))
        })
        .into_iter()
        .chain([RequestedFormatType::AbsoluteHighestFrameRate]);

    let mut last_error = CaptureError::Stopped;
    for format in preferred {
        if stop.load(Ordering::Relaxed) {
            return Err(CaptureError::Stopped);
        }
        let request = RequestedFormat::new::<RgbAFormat>(format);
        let opened = Camera::new(index.clone(), request).and_then(|mut camera| {
            camera.open_stream()?;
            Ok(camera)
        });
        match opened {
            Ok(camera) => {
                log::info!("camera opened with {}", camera.camera_format());
                return Ok(camera);
            }
            Err(err) => last_error = err.into(),
        }
    }
    Err(last_error)
}

fn run_test_pattern(sink: &Sink, background: &SharedBackground) -> Result<(), CaptureError> {
    let mut compositor = Compositor::default();
    let mut pixels = vec![0; (WIDTH * HEIGHT * 4) as usize];
    let mut ticker = Ticker::new(FPS);
    let mut tick = 0;
    while !sink.is_stopped() {
        draw_test_pattern(&mut pixels, tick);
        let choice = *background.lock();
        compositor.apply(choice, &mut pixels, (WIDTH, HEIGHT))?;
        sink.push(&pixels, PixelOrder::Rgba, WIDTH * 4, WIDTH, HEIGHT);
        tick += 1;
        ticker.wait();
    }
    Ok(())
}

/// Colour bars with a white line sweeping across them.
fn draw_test_pattern(pixels: &mut [u8], tick: u32) {
    const BARS: [[u8; 4]; 7] = [
        [191, 191, 191, 255],
        [191, 191, 0, 255],
        [0, 191, 191, 255],
        [0, 191, 0, 255],
        [191, 0, 191, 255],
        [191, 0, 0, 255],
        [0, 0, 191, 255],
    ];
    let line = tick * 8 % WIDTH;
    let row: Vec<u8> = (0..WIDTH)
        .flat_map(|x| {
            if x.abs_diff(line) < 6 {
                [255; 4]
            } else {
                BARS[x as usize * BARS.len() / WIDTH as usize]
            }
        })
        .collect();
    for target in pixels.chunks_exact_mut(row.len()) {
        target.copy_from_slice(&row);
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use rstest::rstest;

    use super::*;

    #[rstest]
    #[case::with_id("usb#1", CameraIndex::String("usb#1".to_owned()))]
    #[case::without_id("", CameraIndex::Index(2))]
    fn lasting_index_should_not_depend_on_the_position(
        #[case] id: &str,
        #[case] expected: CameraIndex,
    ) {
        let device = CameraInfo::new("Camera", "", id, CameraIndex::Index(2));
        assert_eq!(lasting_index(&device), expected);
    }

    const DARK: [u8; 8] = [0, 0, 0, 255, 8, 8, 8, 255];
    const PICTURE: [u8; 8] = [0, 0, 0, 255, 0, 90, 0, 255];

    /// What `BlackStart` says to frames that arrive so many milliseconds after
    /// the camera was opened.
    fn reopenings(frames: &[(u64, [u8; 8])]) -> Vec<bool> {
        let opened = Instant::now();
        let mut black_start = BlackStart::new(opened);
        frames
            .iter()
            .map(|(after, rgba)| {
                black_start.needs_reopening(rgba, opened + Duration::from_millis(*after))
            })
            .collect()
    }

    #[rstest]
    #[case::only_black(&[(0, DARK), (999, DARK), (1000, DARK)], &[false, false, true])]
    #[case::only_once(&[(1000, DARK), (1030, DARK), (9000, DARK)], &[true, false, false])]
    #[case::picture(&[(0, PICTURE), (1000, PICTURE)], &[false, false])]
    #[case::slow_exposure(&[(0, DARK), (500, PICTURE)], &[false, false])]
    #[case::covered_later(&[(0, PICTURE), (5000, DARK)], &[false, false])]
    fn black_start_should_reopen_a_camera_that_never_had_a_picture(
        #[case] frames: &[(u64, [u8; 8])],
        #[case] expected: &[bool],
    ) {
        assert_eq!(reopenings(frames), expected);
    }

    #[test]
    fn wait_for_turn_should_wait_until_the_camera_is_released() {
        let (in_use, stop) = (Mutex::new(()), AtomicBool::new(false));
        let turn = in_use.lock();
        thread::scope(|scope| {
            let next = scope.spawn(|| wait_for_turn(&in_use, &stop).is_some());
            thread::sleep(TURN_INTERVAL * 3);
            let was_waiting = !next.is_finished();
            drop(turn);
            assert!(next.join().unwrap(), "it never got its turn");
            assert!(was_waiting, "two users at a time");
        });
    }

    #[test]
    fn wait_for_turn_should_give_up_when_stopped() {
        let (in_use, stop) = (Mutex::new(()), AtomicBool::new(false));
        let _turn = in_use.lock();
        thread::scope(|scope| {
            let next = scope.spawn(|| wait_for_turn(&in_use, &stop).is_none());
            stop.store(true, Ordering::Relaxed);
            assert!(next.join().unwrap());
        });
    }
}
