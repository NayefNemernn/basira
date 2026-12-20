//! When a photo or video was taken: from inside the file, from its name, or from the file date.

use crate::library::DateSource;
use regex::Regex;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::LazyLock;

/// Only this much of a file is read to find its date.
const READ_AT_MOST: u64 = 256 * 1024;

/// Unix seconds for a date and time, or `None` if the date does not exist.
fn unix_time(y: i64, mo: i64, d: i64, h: i64, mi: i64, s: i64) -> Option<i64> {
    let days_in_month = match mo {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        _ => return None,
    };
    if !(1..=days_in_month).contains(&d) || !(0..24).contains(&h) || !(0..60).contains(&mi) || !(0..61).contains(&s) {
        return None;
    }
    // Days from 1970-01-01 (Howard Hinnant's civil-from-days, reversed).
    let (y2, m2) = if mo <= 2 { (y - 1, mo + 9) } else { (y, mo - 3) };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * m2 + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + s)
}

/// Year, month (1 to 12) and day for Unix seconds, in UTC.
pub fn civil(t: i64) -> (i64, i64, i64) {
    // Howard Hinnant's days-to-civil.
    let z = t.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Unix seconds at the start of a month (1 to 12), in UTC.
pub fn month_start(y: i64, m: i64) -> i64 {
    unix_time(y, m, 1, 0, 0, 0).unwrap_or(0)
}

fn number(text: &str) -> i64 {
    text.parse().unwrap_or(-1)
}

/// "+03:00" as seconds east of UTC.
fn offset_seconds(text: &str) -> Option<i64> {
    let sign = match text.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let (h, m) = text[1..].split_once(':')?;
    Some(sign * (number(h) * 3600 + number(m) * 60))
}

fn ascii(field: &exif::Field) -> Option<String> {
    match &field.value {
        exif::Value::Ascii(parts) => parts.first().map(|p| String::from_utf8_lossy(p).trim().to_string()),
        _ => None,
    }
}

/// The date the camera recorded, from EXIF. Times without an offset are taken as UTC.
pub fn date_inside(path: &Path) -> Option<i64> {
    let file = std::fs::File::open(path).ok()?;
    let mut reader = BufReader::new(file.take(READ_AT_MOST));
    let exif = exif::Reader::new().read_from_container(&mut reader).ok()?;
    for (date_tag, offset_tag) in [
        (exif::Tag::DateTimeOriginal, exif::Tag::OffsetTimeOriginal),
        (exif::Tag::DateTimeDigitized, exif::Tag::OffsetTimeDigitized),
    ] {
        let Some(text) = exif.get_field(date_tag, exif::In::PRIMARY).and_then(ascii) else { continue };
        let Some(caps) = CAMERA.captures(&text) else { continue };
        let n = |i| number(&caps[i]);
        let Some(local) = unix_time(n(1), n(2), n(3), n(4), n(5), n(6)) else { continue };
        if n(1) < 1900 {
            continue;
        }
        let offset = exif.get_field(offset_tag, exif::In::PRIMARY).and_then(ascii).and_then(|o| offset_seconds(&o));
        return Some(local - offset.unwrap_or(0));
    }
    None
}

static CAMERA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{4}):(\d{2}):(\d{2})[ T](\d{2}):(\d{2}):(\d{2})").unwrap());

/// 20190614, optionally followed by 103000, as in IMG_20190614_103000 or IMG-20190614-WA0001.
static COMPACT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|\D)(\d{4})(\d{2})(\d{2})(?:[_\- T]?(\d{2})(\d{2})(\d{2}))?(?:\D|$)").unwrap()
});

/// 2019-06-14, optionally followed by a time such as "at 10.30.00" or "_10-30-00".
static DASHED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?:^|\D)(\d{4})-(\d{2})-(\d{2})(?:(?: at |[ _T])(\d{2})[.:\-](\d{2})[.:\-](\d{2}))?(?:\D|$)").unwrap()
});

fn this_year() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    1970 + now / 31_556_952
}

/// A date written in a file name, from 1990 to next year. Times are taken as UTC.
pub fn date_in_name(name: &str) -> Option<i64> {
    for pattern in [&*COMPACT, &*DASHED] {
        for caps in pattern.captures_iter(name) {
            let n = |i: usize| caps.get(i).map_or(0, |m| number(m.as_str()));
            if !(1990..=this_year() + 1).contains(&n(1)) {
                continue;
            }
            if let Some(t) = unix_time(n(1), n(2), n(3), n(4), n(5), n(6)) {
                return Some(t);
            }
        }
    }
    None
}

/// The best date for a file and where it came from: inside, then name, then file date.
pub fn best_date(path: &Path, name: &str, modified: i64) -> (i64, DateSource) {
    if let Some(t) = date_inside(path) {
        return (t, DateSource::Inside);
    }
    if let Some(t) = date_in_name(name) {
        return (t, DateSource::Name);
    }
    (modified, DateSource::File)
}
