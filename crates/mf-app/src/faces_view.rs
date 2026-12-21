//! What the face screens show, worked out without a window.

use crate::face_desk::PhotoResult;
use mf_core::library::FileRow;
use mf_core::rows::{row_key, rows_from, ClosedRow};
use std::collections::HashMap;

/// A closed row that holds only the files with the face looked for, and where the face is.
#[derive(Clone, Debug)]
pub struct MatchRow {
    pub row: ClosedRow,
    /// Newest first.
    pub files: Vec<(FileRow, [f32; 4])>,
}

/// Groups files into closed rows, in the order in which each row's first file comes.
pub fn match_rows(files: Vec<(FileRow, [f32; 4])>) -> Vec<MatchRow> {
    let rows = rows_from(files.iter().map(|f| f.0.clone()).collect());
    let mut by_row: HashMap<(i64, String, i64), Vec<(FileRow, [f32; 4])>> = HashMap::new();
    for f in files {
        by_row.entry(row_key(&f.0)).or_default().push(f);
    }
    rows.into_iter()
        .map(|row| {
            let mut files = by_row.remove(&(row.root, row.folder.clone(), row.month)).unwrap_or_default();
            files.sort_by_key(|f| std::cmp::Reverse((f.0.taken_at, f.0.key)));
            MatchRow { row, files }
        })
        .collect()
}

/// The strong and the possible matches at or above `cut`, best row first. What counts as
/// strong does not move with the slider: its level was measured.
pub fn split(result: &PhotoResult, strong: f32, cut: f32) -> (Vec<MatchRow>, Vec<MatchRow>) {
    let rows = |from: f32, to: f32| {
        match_rows(result.files.iter().filter(|f| f.score >= from && f.score < to).map(|f| (f.file.clone(), f.place)).collect())
    };
    (rows(strong.max(cut), f32::INFINITY), rows(cut, strong))
}

/// Where the corner marks go in a frame, as x, y, width and height, for a face at `place`
/// (shares of the picture). `fill`: the picture is cropped around the face to fill the frame, as
/// `PreviewCache` does, else it is shown whole. `None` if the shape of the picture is unknown.
pub fn corners(place: [f32; 4], picture: (f32, f32), frame: (f32, f32), fill: bool) -> Option<[f32; 4]> {
    if picture.0 < 1.0 || picture.1 < 1.0 {
        return None;
    }
    let (sx, sy) = (frame.0 / picture.0, frame.1 / picture.1);
    let scale = if fill { sx.max(sy) } else { sx.min(sy) };
    let along = |start: f32, length: f32, picture: f32, frame: f32| {
        let size = picture * scale;
        // Around the face, but not past the edge of the picture.
        let offset = if fill {
            (frame / 2.0 - (start + length / 2.0) * size).clamp((frame - size).min(0.0), 0.0)
        } else {
            (frame - size) / 2.0
        };
        let from = start * size + offset;
        let to = from + length * picture * scale;
        let (a, b) = (from.clamp(0.0, frame), to.clamp(0.0, frame));
        (a, b - a)
    };
    let (x, w) = along(place[0], place[2], picture.0, frame.0);
    let (y, h) = along(place[1], place[3], picture.1, frame.1);
    Some([x, y, w, h])
}

/// The posters of the People page: 3 wide by 4 high, four across, or two in a narrow window.
pub struct PosterGrid {
    count: usize,
    across: usize,
    w: f32,
    h: f32,
}

/// The space between posters and between tiles.
const GAP: f32 = 3.0;

pub fn poster_grid(count: usize, width: f32) -> PosterGrid {
    let across = if width < 760.0 { 2 } else { 4 };
    let w = ((width - GAP * (across - 1) as f32) / across as f32).max(1.0);
    PosterGrid { count, across, w, h: w * 4.0 / 3.0 }
}

/// Square tiles about 150 wide, to choose faces from.
pub fn face_grid(count: usize, width: f32) -> PosterGrid {
    let across = ((width + GAP) / 153.0).floor().max(1.0) as usize;
    let w = ((width - GAP * (across - 1) as f32) / across as f32).max(1.0);
    PosterGrid { count, across, w, h: w }
}

impl PosterGrid {
    pub fn height(&self) -> f64 {
        self.count.div_ceil(self.across) as f64 * (self.h + GAP) as f64
    }

    /// The posters in view, as index and x, y, width and height on the screen.
    pub fn visible(&self, scroll: f64, height: f32) -> Vec<(usize, [f32; 4])> {
        let line = (self.h + GAP) as f64;
        let first = (scroll / line).floor().max(0.0) as usize;
        let last = ((scroll + height as f64) / line).ceil().max(0.0) as usize;
        (first * self.across..(last * self.across).min(self.count))
            .map(|i| {
                let x = (i % self.across) as f32 * (self.w + GAP);
                let y = ((i / self.across) as f64 * line - scroll) as f32;
                (i, [x, y, self.w, self.h])
            })
            .filter(|(_, [_, y, _, h])| y + h > 0.0)
            .collect()
    }
}

/// Which of the timeline's bars belong to these months. `first` is the timeline's first month.
pub fn lit_months(first: i64, bars: usize, months: &[i64]) -> Vec<bool> {
    let mut lit = vec![false; bars];
    for m in months {
        if let Some(bar) = usize::try_from(m - first).ok().and_then(|i| lit.get_mut(i)) {
            *bar = true;
        }
    }
    lit
}
