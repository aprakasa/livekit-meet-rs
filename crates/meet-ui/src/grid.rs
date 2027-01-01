//! Arranges equally sized tiles.

// Tiles take the shape of the space they get, as cameras are cropped to fit. These
// limits on width by height keep a 16:9 camera from losing too much of its picture.
const NARROWEST: f32 = 1.0;
const WIDEST: f32 = 2.0;

/// The outcome of [`arrange`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    /// Tiles per row.
    pub columns: usize,
    /// Width of a full row, gaps included.
    pub row_width: f32,
    /// Width of every tile.
    pub tile_width: f32,
    /// Height of every tile.
    pub tile_height: f32,
}

impl Grid {
    fn area(&self) -> f32 {
        self.tile_width * self.tile_height
    }
}

/// Makes `count` tiles as large as possible within `width` × `height`, with `gap`
/// between them. They fill it unless that would make them very narrow or wide.
///
/// # Examples
/// ```
/// let grid = meet_ui::grid::arrange(4, 1600.0, 900.0, 0.0);
/// assert_eq!((grid.columns, grid.tile_width, grid.tile_height), (2, 800.0, 450.0));
/// ```
#[must_use]
pub fn arrange(count: usize, width: f32, height: f32, gap: f32) -> Grid {
    let count = count.max(1);
    (1..=count)
        .map(|columns| {
            let rows = count.div_ceil(columns);
            let available = |length: f32, tiles: usize| {
                ((length - gap * to_f32(tiles - 1)) / to_f32(tiles)).max(0.0)
            };
            let (cell_width, cell_height) = (available(width, columns), available(height, rows));
            let tile_width = cell_width.min(cell_height * WIDEST);
            Grid {
                columns,
                row_width: tile_width * to_f32(columns) + gap * to_f32(columns - 1),
                tile_width,
                tile_height: cell_height.min(cell_width / NARROWEST),
            }
        })
        // On a tie the fewest columns win.
        .reduce(|best, grid| {
            if grid.area() > best.area() {
                grid
            } else {
                best
            }
        })
        .unwrap_or(Grid {
            columns: 1,
            row_width: 0.0,
            tile_width: 0.0,
            tile_height: 0.0,
        })
}

#[expect(
    clippy::cast_precision_loss,
    reason = "rooms hold far fewer than 2^23 tiles"
)]
fn to_f32(count: usize) -> f32 {
    count as f32
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;

    const GAP: f32 = 8.0;

    #[rstest]
    #[case::alone(1, (1600.0, 900.0), 1)]
    #[case::two_in_a_wide_window(2, (1600.0, 900.0), 2)]
    #[case::two_in_a_tall_window(2, (600.0, 1200.0), 1)]
    #[case::four(4, (1600.0, 900.0), 2)]
    #[case::nine(9, (1600.0, 900.0), 3)]
    #[case::nobody(0, (1600.0, 900.0), 1)]
    fn arrange_should_choose_columns(
        #[case] count: usize,
        #[case] (width, height): (f32, f32),
        #[case] expected: usize,
    ) {
        assert_eq!(arrange(count, width, height, GAP).columns, expected);
    }

    #[rstest]
    fn arrange_should_never_overflow(
        #[values(1, 2, 3, 5, 8, 13, 30)] count: usize,
        #[values((1600.0, 900.0), (400.0, 1000.0), (1200.0, 200.0))] size: (f32, f32),
    ) {
        let grid = arrange(count, size.0, size.1, GAP);
        let used = |tile: f32, tiles: usize| tile * to_f32(tiles) + GAP * to_f32(tiles - 1);
        let height = used(grid.tile_height, count.div_ceil(grid.columns));
        assert!(
            grid.row_width <= size.0 + 0.01 && height <= size.1 + 0.01,
            "{grid:?} with height {height} does not fit in {size:?}"
        );
    }

    #[rstest]
    #[case::four_beside_the_chat(4, (868.0, 660.0), (430.0, 326.0))]
    #[case::alone(1, (1184.0, 660.0), (1184.0, 660.0))]
    #[case::not_too_narrow(1, (300.0, 900.0), (300.0, 300.0))]
    #[case::not_too_wide(1, (1200.0, 300.0), (600.0, 300.0))]
    fn arrange_should_fill_the_space_within_limits(
        #[case] count: usize,
        #[case] (width, height): (f32, f32),
        #[case] expected: (f32, f32),
    ) {
        let grid = arrange(count, width, height, GAP);
        assert_eq!((grid.tile_width, grid.tile_height), expected);
    }

    #[test]
    fn arrange_should_survive_a_window_without_room() {
        assert!(arrange(5, 0.0, 0.0, GAP).tile_width.abs() < f32::EPSILON);
    }
}
