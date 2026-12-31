//! Small grids of numbers, at the resolution of the segmentation model.
#![expect(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "lengths are far below 2^24 and positions are never negative"
)]

pub const WIDTH: usize = 256;
pub const HEIGHT: usize = 144;

/// `WIDTH * HEIGHT` values, row by row.
pub type Plane = Vec<f32>;

/// Averages an RGBA picture into red, green and blue planes from 0 to 1.
pub fn shrink(pixels: &[u8], width: usize, height: usize) -> [Plane; 3] {
    let mut planes = [(); 3].map(|()| Vec::with_capacity(WIDTH * HEIGHT));
    let rows = pixels.as_chunks::<4>().0;
    for y in 0..HEIGHT {
        let ys = cell(y, HEIGHT, height);
        for x in 0..WIDTH {
            let xs = cell(x, WIDTH, width);
            let mut sums = [0_u32; 3];
            for row in ys.clone() {
                for pixel in &rows[row * width + xs.start..row * width + xs.end] {
                    for (sum, value) in sums.iter_mut().zip(pixel) {
                        *sum += u32::from(*value);
                    }
                }
            }
            let scale = 1.0 / (255 * ys.len() * xs.len()) as f32;
            for (plane, sum) in planes.iter_mut().zip(sums) {
                plane.push(sum as f32 * scale);
            }
        }
    }
    planes
}

/// The source positions that cell `index` of `cells` covers; at least one.
fn cell(index: usize, cells: usize, length: usize) -> std::ops::Range<usize> {
    let start = index * length / cells;
    start..((index + 1) * length / cells).max(start + 1)
}

/// Averages every value with its neighbours up to `radius` away, three times,
/// which comes close to a Gaussian blur.
pub fn blur(plane: &mut Plane, radius: usize) {
    let mut turned = vec![0.0; plane.len()];
    for _ in 0..3 {
        // Each pass also swaps rows and columns, so two of them blur both ways.
        blur_rows(plane, &mut turned, WIDTH, radius);
        blur_rows(&turned, plane, HEIGHT, radius);
    }
}

fn blur_rows(source: &[f32], target: &mut [f32], width: usize, radius: usize) {
    let height = source.len() / width;
    for (y, row) in source.chunks_exact(width).enumerate() {
        let mut sum: f32 = row[..radius].iter().sum();
        for x in 0..width {
            if let Some(entering) = row.get(x + radius) {
                sum += entering;
            }
            if x > radius {
                sum -= row[x - radius - 1];
            }
            let count = (x + radius + 1).min(width) - x.saturating_sub(radius);
            target[x * height + y] = sum / count as f32;
        }
    }
}

/// Where the pixels of an enlarged axis fall between the cells of a plane.
pub struct Axis(Vec<(usize, usize, f32)>);

impl Axis {
    pub fn new(cells: usize, length: usize) -> Self {
        let positions = (0..length).map(|index| {
            let position = (index as f32 + 0.5) * cells as f32 / length as f32 - 0.5;
            let position = position.clamp(0.0, (cells - 1) as f32);
            let first = position as usize;
            (first, (first + 1).min(cells - 1), position - first as f32)
        });
        Self(positions.collect())
    }

    /// The row at `index` of the enlarged plane, still at the plane's width.
    pub fn row(&self, plane: &Plane, index: usize) -> [f32; WIDTH] {
        let (first, second, weight) = self.0[index];
        let (first, second) = (&plane[first * WIDTH..], &plane[second * WIDTH..]);
        std::array::from_fn(|x| mix(first[x], second[x], weight))
    }

    /// Enlarges a row to this axis' length.
    pub fn stretch<'a>(&'a self, row: &'a [f32; WIDTH]) -> impl Iterator<Item = f32> + 'a {
        self.0
            .iter()
            .map(|&(first, second, weight)| mix(row[first], row[second], weight))
    }
}

pub fn mix(from: f32, to: f32, weight: f32) -> f32 {
    from + (to - from) * weight
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    fn is_close(plane: &[f32], expected: f32) -> bool {
        plane.iter().all(|value| (value - expected).abs() < 1e-3)
    }

    #[rstest]
    #[case::larger(1280, 720)]
    #[case::uneven(641, 479)]
    #[case::smaller(160, 90)]
    fn shrink_should_keep_a_flat_color(#[case] width: usize, #[case] height: usize) {
        let pixels = [255, 0, 51, 255].repeat(width * height);
        let [red, green, blue] = shrink(&pixels, width, height);
        assert!(is_close(&red, 1.0) && is_close(&green, 0.0) && is_close(&blue, 0.2));
    }

    #[test]
    fn blur_should_keep_a_flat_plane() {
        let mut plane = vec![0.5; WIDTH * HEIGHT];
        blur(&mut plane, 6);
        assert!(is_close(&plane, 0.5));
    }

    #[test]
    fn blur_should_spread_a_point_evenly() {
        let mut plane = vec![0.0; WIDTH * HEIGHT];
        let center = 70 * WIDTH + 100;
        plane[center] = 1.0;
        blur(&mut plane, 2);
        let around = [center - 1, center + 1, center - WIDTH, center + WIDTH];
        assert!(plane[center] < 0.1 && around.iter().all(|&at| plane[at] > 0.01));
    }

    #[test]
    fn axis_should_interpolate_between_cells() {
        let mut plane = vec![0.0; WIDTH * HEIGHT];
        plane[WIDTH..2 * WIDTH].fill(1.0);
        let axis = Axis::new(HEIGHT, HEIGHT * 4);
        let column: Vec<f32> = (0..7).map(|y| axis.row(&plane, y)[0]).collect();
        assert_eq!(column, [0.0, 0.0, 0.125, 0.375, 0.625, 0.875, 0.875]);
    }
}
