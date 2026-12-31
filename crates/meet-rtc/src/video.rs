//! Decoded video, converted for display.

use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Weak};

use futures::StreamExt;
use livekit::webrtc::native::yuv_helper;
use livekit::webrtc::prelude::*;
use livekit::webrtc::video_stream::native::NativeVideoStream;
use parking_lot::Mutex;
use tokio::sync::watch;
use tokio::task::AbortHandle;

/// Pixels in B, G, R, A byte order, rows packed.
pub struct BgraFrame {
    /// Pixels per row.
    pub width: u32,
    /// Number of rows.
    pub height: u32,
    /// `width * height * 4` bytes.
    pub data: Vec<u8>,
}

/// The live picture of one video track.
///
/// Only the latest frame is kept: a slow UI skips frames instead of falling
/// behind. Conversion stops once the last clone is dropped.
#[derive(Clone)]
pub struct VideoFeed(Arc<Inner>);

struct Inner {
    id: u64,
    latest: Mutex<Option<BgraFrame>>,
    version: watch::Sender<u64>,
    /// Size at which the feed is shown, packed as `width << 32 | height`.
    target: AtomicU64,
    task: Mutex<Option<AbortHandle>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(task) = self.task.get_mut().take() {
            task.abort();
        }
    }
}

impl VideoFeed {
    /// Must be called within a tokio runtime.
    pub(crate) fn new(track: RtcVideoTrack, is_mirrored: bool) -> Self {
        static NEXT_ID: AtomicU64 = AtomicU64::new(0);
        let inner = Arc::new(Inner {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            latest: Mutex::new(None),
            version: watch::Sender::new(0),
            target: AtomicU64::new(pack(640, 360)),
            task: Mutex::new(None),
        });
        let stream = NativeVideoStream::new(track);
        let task = tokio::spawn(pump(stream, Arc::downgrade(&inner), is_mirrored));
        *inner.task.lock() = Some(task.abort_handle());
        Self(inner)
    }

    /// Identifies the feed; clones share it.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.0.id
    }

    /// Tells the feed how large it is shown, in physical pixels, so that no
    /// more than that is received, converted and uploaded.
    pub fn set_display_size(&self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.0.target.store(pack(width, height), Ordering::Relaxed);
        }
    }

    pub(crate) fn display_size(&self) -> (u32, u32) {
        unpack(self.0.target.load(Ordering::Relaxed))
    }

    /// Takes the latest frame if it has not been taken yet.
    #[must_use]
    pub fn take_frame(&self) -> Option<BgraFrame> {
        self.0.latest.lock().take()
    }

    /// Changes whenever a frame arrives, and closes with the feed.
    #[must_use]
    pub fn frames(&self) -> watch::Receiver<u64> {
        self.0.version.subscribe()
    }
}

impl PartialEq for VideoFeed {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id
    }
}

impl fmt::Debug for VideoFeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("VideoFeed").field(&self.0.id).finish()
    }
}

fn pack(width: u32, height: u32) -> u64 {
    (u64::from(width) << 32) | u64::from(height)
}

#[expect(clippy::cast_possible_truncation, reason = "each half is 32 bits")]
fn unpack(size: u64) -> (u32, u32) {
    ((size >> 32) as u32, size as u32)
}

async fn pump(mut stream: NativeVideoStream, feed: Weak<Inner>, is_mirrored: bool) {
    while let Some(frame) = stream.next().await {
        let Some(feed) = feed.upgrade() else { break };
        let target = unpack(feed.target.load(Ordering::Relaxed));
        let mut picture = convert(frame.buffer.to_i420(), frame.rotation, target);
        if is_mirrored {
            mirror(&mut picture);
        }
        *feed.latest.lock() = Some(picture);
        feed.version.send_modify(|version| *version += 1);
    }
}

fn convert(mut buffer: I420Buffer, rotation: VideoRotation, target: (u32, u32)) -> BgraFrame {
    let target = match rotation {
        VideoRotation::VideoRotation90 | VideoRotation::VideoRotation270 => (target.1, target.0),
        _ => target,
    };
    let (width, height) = fit_within((buffer.width(), buffer.height()), target);
    if (width, height) != (buffer.width(), buffer.height()) {
        buffer = buffer.scale(width.cast_signed(), height.cast_signed());
    }

    let mut data = vec![0; width as usize * height as usize * 4];
    let (stride_y, stride_u, stride_v) = buffer.strides();
    let (y, u, v) = buffer.data();
    // libyuv names formats by register order: "ARGB" is B, G, R, A in memory.
    yuv_helper::i420_to_argb(
        y,
        stride_y,
        u,
        stride_u,
        v,
        stride_v,
        &mut data,
        width * 4,
        width.cast_signed(),
        height.cast_signed(),
    );
    let frame = BgraFrame {
        width,
        height,
        data,
    };
    match rotation {
        VideoRotation::VideoRotation0 => frame,
        VideoRotation::VideoRotation90 => rotate(&frame, 1),
        VideoRotation::VideoRotation180 => rotate(&frame, 2),
        VideoRotation::VideoRotation270 => rotate(&frame, 3),
    }
}

/// The largest even size with the aspect ratio of `size` that is needed to
/// fill `target`, never larger than `size` itself.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "lengths are positive and never exceed `size`"
)]
fn fit_within(size: (u32, u32), target: (u32, u32)) -> (u32, u32) {
    let (width, height) = (f64::from(size.0), f64::from(size.1));
    let scale = (f64::from(target.0) / width).max(f64::from(target.1) / height);
    if scale >= 1.0 {
        return size;
    }
    let even = |length: f64| ((length * scale / 2.0).ceil() as u32 * 2).max(2);
    (even(width).min(size.0), even(height).min(size.1))
}

/// Swaps left and right.
fn mirror(frame: &mut BgraFrame) {
    for row in frame.data.chunks_exact_mut(frame.width as usize * 4) {
        row.as_chunks_mut::<4>().0.reverse();
    }
}

/// Rotates clockwise by `quarters` × 90°; phones send their video unrotated.
fn rotate(frame: &BgraFrame, quarters: u8) -> BgraFrame {
    let (width, height) = (frame.width as usize, frame.height as usize);
    let (new_width, new_height) = if quarters % 2 == 1 {
        (frame.height, frame.width)
    } else {
        (frame.width, frame.height)
    };
    let mut data = vec![0; frame.data.len()];
    for (index, pixel) in frame.data.as_chunks::<4>().0.iter().enumerate() {
        let (x, y) = (index % width, index / width);
        let (new_x, new_y) = match quarters {
            1 => (height - 1 - y, x),
            2 => (width - 1 - x, height - 1 - y),
            3 => (y, width - 1 - x),
            _ => (x, y),
        };
        let offset = (new_y * new_width as usize + new_x) * 4;
        data[offset..offset + 4].copy_from_slice(pixel);
    }
    BgraFrame {
        width: new_width,
        height: new_height,
        data,
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    /// Two rows of numbered pixels: `1 2 3` above `4 5 6`.
    fn numbered() -> BgraFrame {
        BgraFrame {
            width: 3,
            height: 2,
            data: (1..=6u8).flat_map(|pixel| [pixel; 4]).collect(),
        }
    }

    /// Width, height and the number of each pixel.
    fn layout(frame: &BgraFrame) -> (u32, u32, Vec<u8>) {
        let pixels = frame.data.as_chunks::<4>().0.iter().map(|pixel| pixel[0]);
        (frame.width, frame.height, pixels.collect())
    }

    #[rstest]
    #[case::same_shape((1280, 720), (640, 360), (640, 360))]
    #[case::covers_a_square((1280, 720), (300, 300), (534, 300))]
    #[case::never_enlarges((640, 360), (1920, 1080), (640, 360))]
    #[case::keeps_odd_sizes((641, 361), (641, 361), (641, 361))]
    fn fit_within_should_return(
        #[case] size: (u32, u32),
        #[case] target: (u32, u32),
        #[case] expected: (u32, u32),
    ) {
        assert_eq!(fit_within(size, target), expected);
    }

    #[test]
    fn mirror_should_swap_left_and_right() {
        let mut frame = numbered();
        mirror(&mut frame);
        assert_eq!(layout(&frame), (3, 2, vec![3, 2, 1, 6, 5, 4]));
    }

    #[rstest]
    #[case::quarter(1, (2, 3, vec![4, 1, 5, 2, 6, 3]))]
    #[case::half(2, (3, 2, vec![6, 5, 4, 3, 2, 1]))]
    #[case::three_quarters(3, (2, 3, vec![3, 6, 2, 5, 1, 4]))]
    fn rotate_should_turn_clockwise(#[case] quarters: u8, #[case] expected: (u32, u32, Vec<u8>)) {
        assert_eq!(layout(&rotate(&numbered(), quarters)), expected);
    }

    #[test]
    fn convert_should_scale_down_to_the_target() {
        let frame = convert(
            I420Buffer::new_black(64, 36),
            VideoRotation::VideoRotation0,
            (32, 18),
        );
        assert_eq!(
            (frame.width, frame.height, frame.data.len()),
            (32, 18, 32 * 18 * 4)
        );
    }

    #[test]
    fn convert_should_make_black_opaque() {
        let frame = convert(
            I420Buffer::new_black(2, 2),
            VideoRotation::VideoRotation0,
            (2, 2),
        );
        assert_eq!(frame.data, [0, 0, 0, 255].repeat(4));
    }
}
