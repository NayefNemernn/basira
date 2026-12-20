//! Positions of mixed-size photo tiles, worked out only for what is on screen.

const GAP: f64 = 3.0;

/// The repeating pattern for wide windows: column, row, width and height in cells.
const WIDE: [(u8, u8, u8, u8); 16] = [
    (0, 0, 3, 2), (3, 0, 1, 1), (4, 0, 1, 1), (5, 0, 1, 1),
    (3, 1, 2, 1), (5, 1, 1, 1),
    (0, 2, 1, 1), (1, 2, 2, 1), (3, 2, 1, 1), (4, 2, 1, 1), (5, 2, 1, 1),
    (0, 3, 1, 1), (1, 3, 2, 1), (3, 3, 1, 1), (4, 3, 1, 1), (5, 3, 1, 1),
];
const NARROW: [(u8, u8, u8, u8); 2] = [(0, 0, 1, 1), (1, 0, 1, 1)];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub index: usize,
    pub x: f32,
    /// Distance from the top of the visible area, so it stays exact on very long pages.
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct Grid {
    count: usize,
    pattern: &'static [(u8, u8, u8, u8)],
    /// Distance from one column or row to the next, gap included.
    col: f64,
    row: f64,
}

impl Grid {
    pub fn new(count: usize, width: f32) -> Grid {
        let width = if width.is_finite() { (width as f64).max(1.0) } else { 1.0 };
        let (pattern, cols, row_h): (&'static [_], f64, f64) =
            if width < 820.0 { (&NARROW, 2.0, 0.34 * width) } else { (&WIDE, 6.0, 0.132 * width) };
        Grid { count, pattern, col: (width + GAP) / cols, row: row_h + GAP }
    }

    fn rows_per_block(&self) -> usize {
        if self.pattern.len() == WIDE.len() { 4 } else { 1 }
    }

    /// Height of the whole page.
    pub fn height(&self) -> f64 {
        if self.count == 0 {
            return 0.0;
        }
        let full = self.count / self.pattern.len();
        let rest = &self.pattern[..self.count % self.pattern.len()];
        let rest_rows = rest.iter().map(|c| (c.1 + c.3) as usize).max().unwrap_or(0);
        (full * self.rows_per_block() + rest_rows) as f64 * self.row - GAP
    }

    /// The tiles that touch the area from `top` to `top + view_h`.
    pub fn visible(&self, top: f64, view_h: f32) -> Vec<Tile> {
        let top = if top.is_finite() { top } else { 0.0 };
        let bottom = top + view_h as f64;
        let per_block = self.pattern.len();
        let block_h = self.rows_per_block() as f64 * self.row;
        let blocks = self.count.div_ceil(per_block);
        let first = ((top / block_h).floor().max(0.0) as usize).min(blocks);
        let last = ((bottom / block_h).ceil().max(0.0) as usize).min(blocks);
        let mut tiles = Vec::new();
        for block in first..last {
            for (i, &(c, r, w, h)) in self.pattern.iter().enumerate() {
                let index = block * per_block + i;
                let y = block as f64 * block_h + r as f64 * self.row;
                let height = h as f64 * self.row - GAP;
                if index < self.count && y < bottom && y + height > top {
                    tiles.push(Tile {
                        index,
                        x: (c as f64 * self.col) as f32,
                        y: (y - top) as f32,
                        w: (w as f64 * self.col - GAP).max(0.0) as f32,
                        h: height as f32,
                    });
                }
            }
        }
        tiles
    }
}
