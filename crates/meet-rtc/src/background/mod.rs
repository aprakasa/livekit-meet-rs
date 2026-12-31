//! Hides what is behind the user of a camera.

mod plane;
mod segmenter;

use std::sync::Arc;

use image::imageops::FilterType;
use image::{ImageFormat, RgbaImage};
use parking_lot::Mutex;

use plane::{Axis, HEIGHT, Plane, WIDTH, mix};
use segmenter::Segmenter;

/// In cells of the segmentation model, 256 of which span the picture.
const BLUR_RADIUS: usize = 5;
/// People are found in every other frame, which leaves time for the rest.
const FRAMES_PER_MASK: u32 = 2;
/// How much a new mask counts against the previous ones, against flickering.
const MASK_WEIGHT: f32 = 0.7;

/// What others see behind the user.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Background {
    /// The real background.
    #[default]
    None,
    /// The real background, out of focus.
    Blur,
    /// A tidy wall with a desk lamp.
    Desk,
    /// A road into the mountains.
    Nature,
}

impl Background {
    /// Every choice, in the order to offer them.
    pub const ALL: [Self; 4] = [Self::None, Self::Blur, Self::Desk, Self::Nature];

    /// The name to show in a list.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Blur => "Blur",
            Self::Desk => "Desk",
            Self::Nature => "Nature",
        }
    }

    /// The picture that replaces the background, as a JPEG file.
    #[must_use]
    pub fn picture(self) -> Option<&'static [u8]> {
        match self {
            Self::None | Self::Blur => None,
            Self::Desk => Some(include_bytes!("../../assets/desk.jpg")),
            Self::Nature => Some(include_bytes!("../../assets/nature.jpg")),
        }
    }
}

/// The choice, which may change while the camera is running.
pub type SharedBackground = Arc<Mutex<Background>>;

/// Why the background could not be hidden.
#[derive(Debug, thiserror::Error)]
pub enum BackgroundError {
    #[error("could not find the person: {0}")]
    Segmentation(String),
    #[error("could not read the picture: {0}")]
    Picture(#[from] image::ImageError),
}

/// Applies a [`Background`] to the frames of one camera.
#[derive(Default)]
pub struct Compositor {
    /// Loaded on first use.
    segmenter: Option<Segmenter>,
    frames: u32,
    mask: Option<Plane>,
    backdrop: Option<Backdrop>,
}

struct Backdrop {
    background: Background,
    size: (u32, u32),
    content: Content,
}

enum Content {
    /// Red, green and blue from 0 to 1.
    Blurred([Plane; 3]),
    /// As large as the frame.
    Picture(RgbaImage),
}

impl Compositor {
    /// Changes a frame of packed RGBA pixels in place.
    ///
    /// After an error the frame still shows the real background and must not
    /// be sent.
    pub fn apply(
        &mut self,
        background: Background,
        pixels: &mut [u8],
        (width, height): (u32, u32),
    ) -> Result<(), BackgroundError> {
        if background == Background::None {
            self.mask = None;
            self.backdrop = None;
            return Ok(());
        }

        let is_current = self.backdrop.as_ref().is_some_and(|backdrop| {
            backdrop.background == background && backdrop.size == (width, height)
        });
        let is_due = self.frames.is_multiple_of(FRAMES_PER_MASK);
        self.frames = self.frames.wrapping_add(1);

        if is_due || !is_current || self.mask.is_none() {
            let segmenter = match &self.segmenter {
                Some(segmenter) => segmenter,
                None => self.segmenter.insert(Segmenter::load()?),
            };
            let colors = plane::shrink(pixels, width as usize, height as usize);
            let mut mask = segmenter.run(&colors)?;
            if let Some(previous) = &self.mask {
                for (value, previous) in mask.iter_mut().zip(previous) {
                    *value = mix(*previous, *value, MASK_WEIGHT);
                }
            }
            if background == Background::Blur {
                self.backdrop = Some(Backdrop {
                    background,
                    size: (width, height),
                    content: Content::Blurred(blur_behind(colors, &mask)),
                });
            }
            self.mask = Some(mask);
        }
        if let Some(picture) = background.picture()
            && !is_current
        {
            let picture = image::load_from_memory_with_format(picture, ImageFormat::Jpeg)?
                .resize_to_fill(width, height, FilterType::Triangle)
                .into_rgba8();
            self.backdrop = Some(Backdrop {
                background,
                size: (width, height),
                content: Content::Picture(picture),
            });
        }

        if let (Some(mask), Some(backdrop)) = (&self.mask, &self.backdrop) {
            compose(
                pixels,
                (width as usize, height as usize),
                mask,
                &backdrop.content,
            );
        }
        Ok(())
    }
}

/// Blurs the background only, or the person would glow into it.
fn blur_behind(mut colors: [Plane; 3], mask: &Plane) -> [Plane; 3] {
    // Never quite zero, so that there is a color behind the person, too.
    let mut weights: Plane = mask.iter().map(|person| 1.001 - person).collect();
    for color in &mut colors {
        for (value, weight) in color.iter_mut().zip(&weights) {
            *value *= weight;
        }
        plane::blur(color, BLUR_RADIUS);
    }
    plane::blur(&mut weights, BLUR_RADIUS);
    for color in &mut colors {
        for (value, weight) in color.iter_mut().zip(&weights) {
            *value /= weight;
        }
    }
    colors
}

/// Puts the parts of the frame that `mask` marks as a person over `content`.
fn compose(pixels: &mut [u8], (width, height): (usize, usize), mask: &Plane, content: &Content) {
    let columns = Axis::new(WIDTH, width);
    let rows = Axis::new(HEIGHT, height);
    for (y, line) in pixels.chunks_exact_mut(width * 4).enumerate() {
        let line = line.as_chunks_mut::<4>().0;
        let mask = rows.row(mask, y);
        let people = columns.stretch(&mask).map(sharpen);
        match content {
            Content::Blurred(colors) => {
                let [red, green, blue] = colors.each_ref().map(|color| rows.row(color, y));
                let behind = columns
                    .stretch(&red)
                    .zip(columns.stretch(&green))
                    .zip(columns.stretch(&blue));
                for ((pixel, person), ((red, green), blue)) in
                    line.iter_mut().zip(people).zip(behind)
                {
                    cover(pixel, person, [red * 255.0, green * 255.0, blue * 255.0]);
                }
            }
            Content::Picture(picture) => {
                let start = y * width * 4;
                let behind = picture.as_raw()[start..start + width * 4]
                    .as_chunks::<4>()
                    .0;
                for ((pixel, person), behind) in line.iter_mut().zip(people).zip(behind) {
                    let [red, green, blue, _] = behind.map(f32::from);
                    cover(pixel, person, [red, green, blue]);
                }
            }
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a mix of two colors stays between them"
)]
fn cover(pixel: &mut [u8; 4], person: f32, behind: [f32; 3]) {
    for (value, behind) in pixel.iter_mut().zip(behind) {
        *value = (mix(behind, f32::from(*value), person) + 0.5) as u8;
    }
}

/// Narrows the soft edge that enlarging the mask leaves around a person.
fn sharpen(person: f32) -> f32 {
    let person = ((person - 0.3) / 0.45).clamp(0.0, 1.0);
    person * person * (3.0 - 2.0 * person)
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const SIZE: (u32, u32) = (640, 360);

    /// Black and white stripes, two pixels wide.
    fn stripes() -> Vec<u8> {
        let row = [[0, 0, 0, 255], [0, 0, 0, 255], [255; 4], [255; 4]].concat();
        row.repeat((SIZE.0 * SIZE.1 / 4) as usize)
    }

    fn picture_on(mask: f32, content: &Content) -> Vec<u8> {
        let mut pixels = stripes();
        let size = (SIZE.0 as usize, SIZE.1 as usize);
        compose(&mut pixels, size, &vec![mask; WIDTH * HEIGHT], content);
        pixels
    }

    fn green() -> Content {
        Content::Picture(RgbaImage::from_pixel(
            SIZE.0,
            SIZE.1,
            image::Rgba([0, 200, 0, 255]),
        ))
    }

    #[test]
    fn compose_should_keep_people() {
        assert_eq!(picture_on(1.0, &green()), stripes());
    }

    #[test]
    fn compose_should_replace_everything_else() {
        let pixels = picture_on(0.0, &green());
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [0, 200, 0, 255])
        );
    }

    #[test]
    fn compose_should_enlarge_a_blurred_background() {
        let grey = Content::Blurred([(); 3].map(|()| vec![0.4; WIDTH * HEIGHT]));
        let pixels = picture_on(0.0, &grey);
        assert!(
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| *pixel == [102, 102, 102, 255])
        );
    }

    #[test]
    fn blur_behind_should_not_spread_the_person() {
        let mask: Plane = (0..WIDTH * HEIGHT)
            .map(|at| f32::from(at % WIDTH < 100))
            .collect();
        // A white person in front of a black wall.
        let colors = blur_behind([(); 3].map(|()| mask.clone()), &mask);
        assert!(colors[0][70 * WIDTH + 104] < 0.01);
    }

    #[test]
    fn apply_should_leave_the_frame_alone_without_a_background() {
        let mut pixels = stripes();
        Compositor::default()
            .apply(Background::None, &mut pixels, SIZE)
            .unwrap();
        assert_eq!(pixels, stripes());
    }

    #[rstest]
    #[case::blur(Background::Blur)]
    #[case::desk(Background::Desk)]
    #[case::nature(Background::Nature)]
    fn apply_should_hide_a_room_without_people(#[case] background: Background) {
        let mut pixels = stripes();
        Compositor::default()
            .apply(background, &mut pixels, SIZE)
            .unwrap();
        let contrast = |pixels: &[u8]| {
            let pixels = pixels.as_chunks::<4>().0;
            pixels
                .windows(3)
                .map(|p| u64::from(p[0][0].abs_diff(p[2][0])))
                .sum::<u64>()
        };
        assert!(contrast(&pixels) * 10 < contrast(&stripes()));
    }

    #[test]
    fn apply_should_follow_a_change_of_resolution() {
        let mut compositor = Compositor::default();
        compositor
            .apply(Background::Desk, &mut stripes(), SIZE)
            .unwrap();
        let mut smaller = vec![0; 320 * 180 * 4];
        assert!(
            compositor
                .apply(Background::Desk, &mut smaller, (320, 180))
                .is_ok()
        );
    }
}
