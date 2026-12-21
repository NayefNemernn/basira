//! Closed rows: the files of one folder in one month, shown as one line with a few previews.

use crate::dates::{civil, month_start};
use crate::library::{first_id, file_row, kind_code, split_rel, FileRow, Kind, Library, DateSource, ROW_COLUMNS, YEAR_1, YEAR_9999};
use rusqlite::{params, OptionalExtension, Result, Transaction};
use std::collections::{HashMap, HashSet};

/// A row shows at most this many previews.
pub const PREVIEWS: usize = 5;
/// Photos taken this close to one already chosen are skipped, so a burst shows once.
const BURST_SECONDS: i64 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct ClosedRow {
    pub root: i64,
    /// Months counted from year 0: year × 12 + month − 1.
    pub month: i64,
    pub title: String,
    pub folder: String,
    pub first: i64,
    pub last: i64,
    pub photos: u64,
    pub videos: u64,
    pub documents: u64,
    pub others: u64,
    pub size: u64,
    pub preview_keys: Vec<i64>,
    pub cover_key: Option<i64>,
    /// Some dates are only file dates, which copying can change.
    pub uncertain_dates: bool,
}

fn month_key(taken_at: i64) -> i64 {
    let (y, m, _) = civil(taken_at.clamp(YEAR_1, YEAR_9999));
    y * 12 + m - 1
}

/// The order ids of a month's files: from the first, up to but not including the last.
fn order_range(month: i64) -> (i64, i64) {
    let (y, m) = (month.div_euclid(12), month.rem_euclid(12) + 1);
    let next = if m == 12 { month_start(y + 1, 1) } else { month_start(y, m + 1) };
    let start = first_id(month_start(y, m).max(YEAR_1));
    // The last month holds every later date, which is clamped into it.
    let end = if next > YEAR_9999 { i64::MAX } else { first_id(next) };
    (start, end)
}

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
    "November", "December",
];

/// A camera folder such as 100CANON or 101APPLE: three digits, then five letters or digits.
fn is_camera_folder(name: &str) -> bool {
    let b = name.as_bytes();
    b.len() == 8 && b[..3].iter().all(u8::is_ascii_digit) && b[3..].iter().all(u8::is_ascii_alphanumeric)
}

/// The folder's own name, or the month when the name says nothing (empty, a number, a camera folder).
pub fn title(folder: &str, month: i64) -> String {
    let name = folder.rsplit('/').next().unwrap_or("").trim();
    let says_nothing = name.is_empty()
        || name.chars().all(|c| c.is_ascii_digit())
        || name.eq_ignore_ascii_case("DCIM")
        || is_camera_folder(name);
    if says_nothing {
        format!("{} {}", MONTHS[month.rem_euclid(12) as usize], month.div_euclid(12))
    } else {
        name.to_string()
    }
}

/// New files of one row: what they add to its counts.
#[derive(Default)]
struct Added {
    first: i64,
    last: i64,
    kinds: [i64; 4],
    size: i64,
    uncertain: i64,
}

/// The rows a write touched. Rows with only new files get their counts added to; rows where
/// files changed, moved or went are counted again from their files before the write ends.
#[derive(Default)]
pub(crate) struct Touched {
    recount: HashSet<(i64, String, i64)>,
    added: HashMap<(i64, String, i64), Added>,
}

impl Touched {
    pub(crate) fn add(&mut self, root: i64, folder: &str, taken_at: i64) {
        self.recount.insert((root, folder.to_string(), month_key(taken_at)));
    }

    pub(crate) fn add_new(&mut self, root: i64, folder: &str, taken_at: i64, kind: Kind, size: i64, source: DateSource) {
        let a = self.added.entry((root, folder.to_string(), month_key(taken_at))).or_insert(Added {
            first: taken_at,
            last: taken_at,
            ..Added::default()
        });
        a.first = a.first.min(taken_at);
        a.last = a.last.max(taken_at);
        a.kinds[kind_code(kind) as usize] += 1;
        a.size = a.size.saturating_add(size);
        a.uncertain += i64::from(source == DateSource::File);
    }

    pub(crate) fn refresh(&self, tx: &Transaction) -> Result<()> {
        for ((root, folder, month), a) in &self.added {
            if self.recount.contains(&(*root, folder.clone(), *month)) {
                continue;
            }
            tx.prepare_cached(
                "INSERT INTO rows (root, folder, month, first, last, photos, videos, documents,
                 others, size, uncertain) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)
                 ON CONFLICT (root, folder, month) DO UPDATE SET
                 first = min(first, excluded.first), last = max(last, excluded.last),
                 photos = photos + excluded.photos, videos = videos + excluded.videos,
                 documents = documents + excluded.documents, others = others + excluded.others,
                 size = size + excluded.size, uncertain = uncertain + excluded.uncertain",
            )?
            .execute(params![
                root, folder, month, a.first, a.last, a.kinds[0], a.kinds[1], a.kinds[2], a.kinds[3],
                a.size, a.uncertain
            ])?;
        }
        for (root, folder, month) in &self.recount {
            let (from, to) = order_range(*month);
            let counts: (i64, Option<i64>, Option<i64>, i64, i64, i64, i64, i64, i64) = tx
                .prepare_cached(
                    "SELECT count(*), min(taken_at), max(taken_at),
                     total(kind = ?5), total(kind = ?6), total(kind = ?7), total(kind = ?8),
                     total(size), total(date_source = ?9)
                     FROM files WHERE root = ?1 AND folder = ?2 AND order_id >= ?3 AND order_id < ?4",
                )?
                .query_row(
                    params![
                        root, folder, from, to,
                        kind_code(Kind::Photo), kind_code(Kind::Video), kind_code(Kind::Document), kind_code(Kind::Other),
                        crate::library::source_code(DateSource::File)
                    ],
                    |r| {
                        let n = |i| r.get::<_, f64>(i).map(|v| v as i64);
                        Ok((r.get(0)?, r.get(1)?, r.get(2)?, n(3)?, n(4)?, n(5)?, n(6)?, n(7)?, n(8)?))
                    },
                )?;
            match counts {
                (0, ..) | (_, None, ..) | (_, _, None, ..) => {
                    tx.prepare_cached("DELETE FROM rows WHERE root = ? AND folder = ? AND month = ?")?
                        .execute(params![root, folder, month])?;
                }
                (_, Some(first), Some(last), photos, videos, documents, others, size, uncertain) => {
                    tx.prepare_cached(
                        "INSERT OR REPLACE INTO rows (root, folder, month, first, last, photos, videos,
                         documents, others, size, uncertain) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    )?
                    .execute(params![root, folder, month, first, last, photos, videos, documents, others, size, uncertain])?;
                }
            }
        }
        Ok(())
    }
}

/// Up to `PREVIEWS` photos spread evenly over first..last. `next_from(t)` gives the first photo
/// taken at `t` or later, as (key, taken_at).
fn spread(first: i64, last: i64, mut next_from: impl FnMut(i64) -> Result<Option<(i64, i64)>>) -> Result<Vec<i64>> {
    let mut keys = Vec::new();
    let mut after = i64::MIN;
    for i in 0..PREVIEWS as i64 {
        let target = first + ((last as i128 - first as i128) * i as i128 / PREVIEWS as i128) as i64;
        let from = target.max(after.saturating_add(BURST_SECONDS));
        // Nothing from here on: later targets would find nothing either.
        let Some((key, taken_at)) = next_from(from)? else { break };
        keys.push(key);
        after = taken_at;
    }
    Ok(keys)
}

fn row_previews(lib: &Library, root: i64, folder: &str, month: i64, first: i64, last: i64) -> Result<Vec<i64>> {
    let (lo, hi) = order_range(month);
    let mut find = lib.connection().prepare_cached(
        "SELECT f.key, f.taken_at FROM files f JOIN previews p ON p.key = f.key
         WHERE f.root = ?1 AND f.folder = ?2 AND f.order_id >= ?3 AND f.order_id < ?4
         AND f.kind = ?5 AND p.small IS NOT NULL ORDER BY f.order_id LIMIT 1",
    )?;
    spread(first, last, |t| {
        find.query_row(params![root, folder, first_id(t).max(lo), hi, kind_code(Kind::Photo)], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()
    })
}

/// Rows of the whole library, newest first.
pub fn library_rows(lib: &Library, offset: usize, count: usize) -> Result<Vec<ClosedRow>> {
    let found: Vec<(i64, String, i64, i64, i64, [i64; 6])> = lib
        .connection()
        .prepare_cached(
            "SELECT root, folder, month, first, last, photos, videos, documents, others, size, uncertain
             FROM rows ORDER BY month DESC, last DESC LIMIT ? OFFSET ?",
        )?
        .query_map(params![count as i64, offset as i64], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?,
                [r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?]))
        })?
        .collect::<Result<_>>()?;
    found
        .into_iter()
        .map(|(root, folder, month, first, last, [photos, videos, documents, others, size, uncertain])| {
            let preview_keys =
                if photos > 0 { row_previews(lib, root, &folder, month, first, last)? } else { Vec::new() };
            Ok(ClosedRow {
                root,
                month,
                title: title(&folder, month),
                cover_key: preview_keys.first().copied(),
                preview_keys,
                folder,
                first,
                last,
                photos: photos as u64,
                videos: videos as u64,
                documents: documents as u64,
                others: others as u64,
                size: size as u64,
                uncertain_dates: uncertain > 0,
            })
        })
        .collect()
}

/// The row a file belongs to: its added folder, folder and month.
pub fn row_key(f: &FileRow) -> (i64, String, i64) {
    (f.root, split_rel(&f.rel).1.to_string(), month_key(f.taken_at))
}

/// Groups search results into rows the same way, keeping their order (newest first).
pub fn rows_from(hits: Vec<FileRow>) -> Vec<ClosedRow> {
    let mut rows: Vec<ClosedRow> = Vec::new();
    let mut photos: Vec<Vec<(i64, i64)>> = Vec::new();
    let mut at: HashMap<(i64, String, i64), usize> = HashMap::new();
    for hit in hits {
        let (_, folder, month) = row_key(&hit);
        let i = *at.entry((hit.root, folder.clone(), month)).or_insert_with(|| {
            rows.push(ClosedRow {
                root: hit.root,
                month,
                title: title(&folder, month),
                folder,
                first: hit.taken_at,
                last: hit.taken_at,
                photos: 0,
                videos: 0,
                documents: 0,
                others: 0,
                size: 0,
                preview_keys: Vec::new(),
                cover_key: None,
                uncertain_dates: false,
            });
            photos.push(Vec::new());
            rows.len() - 1
        });
        let row = &mut rows[i];
        row.first = row.first.min(hit.taken_at);
        row.last = row.last.max(hit.taken_at);
        row.size += hit.size;
        row.uncertain_dates |= hit.date_source == DateSource::File;
        match hit.kind {
            Kind::Photo => {
                row.photos += 1;
                photos[i].push((hit.taken_at, hit.key));
            }
            Kind::Video => row.videos += 1,
            Kind::Document => row.documents += 1,
            Kind::Other => row.others += 1,
        }
    }
    for (row, mut list) in rows.iter_mut().zip(photos) {
        list.sort_unstable();
        let keys = spread(row.first, row.last, |t| {
            let at = list.partition_point(|(taken, _)| *taken < t);
            Ok(list.get(at).map(|(taken, key)| (*key, *taken)))
        });
        row.preview_keys = keys.unwrap_or_default();
        row.cover_key = row.preview_keys.first().copied();
    }
    rows
}

/// The files of one row, newest first.
pub fn row_files(lib: &Library, row: &ClosedRow, offset: usize, count: usize) -> Result<Vec<FileRow>> {
    let (lo, hi) = order_range(row.month);
    lib.connection()
        .prepare_cached(&format!(
            "SELECT {ROW_COLUMNS} FROM files f JOIN roots r ON r.id = f.root
             WHERE f.root = ?1 AND f.folder = ?2 AND f.order_id >= ?3 AND f.order_id < ?4
             ORDER BY f.order_id DESC LIMIT ?5 OFFSET ?6"
        ))?
        .query_map(params![row.root, row.folder, lo, hi, count as i64, offset as i64], file_row)?
        .collect()
}

/// Files per month, oldest month first, for the timeline.
pub fn month_counts(lib: &Library) -> Result<Vec<(i64, u64)>> {
    lib.connection()
        .prepare_cached(
            "SELECT month, sum(photos + videos + documents + others) FROM rows GROUP BY month ORDER BY month",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as u64)))?
        .collect()
}

/// How many rows come before the first row of `month` in the library (newest first), so the
/// timeline can jump there.
pub fn rows_before_month(lib: &Library, month: i64) -> Result<usize> {
    lib.connection()
        .query_row("SELECT count(*) FROM rows WHERE month > ?", [month], |r| r.get::<_, i64>(0))
        .map(|n| n as usize)
}

/// "June 2019" for a month counted from year 0.
pub fn month_name(month: i64) -> String {
    format!("{} {}", MONTHS[month.rem_euclid(12) as usize], month.div_euclid(12))
}

/// The month of a date, counted from year 0.
pub fn month_of(taken_at: i64) -> i64 {
    month_key(taken_at)
}
