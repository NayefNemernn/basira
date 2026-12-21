//! Camera RAW files (CR2, NEF, ARW, DNG): finds the ordinary JPEG the camera stored inside.
//! The sensor's own data is never read.

use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

/// More directories than any camera writes; stops files that point in circles.
const DIRECTORIES: usize = 32;
const TAGS: u16 = 1_000;
/// The start of each JPEG is read up to here to see its kind and size.
const HEAD: u64 = 64 * 1024;

pub(crate) struct Raw {
    pub jpeg: Option<Vec<u8>>,
    /// The EXIF orientation, 1 to 8.
    pub orientation: u32,
}

/// Whether the name is one of the RAW kinds read here.
pub(crate) fn is_raw_name(path: &Path) -> bool {
    path.extension().is_some_and(|e| ["cr2", "nef", "arw", "dng"].iter().any(|r| e.eq_ignore_ascii_case(r)))
}

struct Reader<F> {
    file: F,
    len: u64,
    big_endian: bool,
}

impl<F: Read + Seek> Reader<F> {
    /// Bytes from the file, or `None` if they are not all there.
    fn bytes(&mut self, at: u64, n: u64) -> io::Result<Option<Vec<u8>>> {
        if at.checked_add(n).is_none_or(|end| end > self.len) {
            return Ok(None);
        }
        let mut buf = vec![0; n as usize];
        self.file.seek(SeekFrom::Start(at))?;
        self.file.read_exact(&mut buf)?;
        Ok(Some(buf))
    }
    fn n16(&self, b: &[u8]) -> u16 {
        let b = [b[0], b[1]];
        if self.big_endian { u16::from_be_bytes(b) } else { u16::from_le_bytes(b) }
    }
    fn n32(&self, b: &[u8]) -> u32 {
        let b = [b[0], b[1], b[2], b[3]];
        if self.big_endian { u32::from_be_bytes(b) } else { u32::from_le_bytes(b) }
    }
}

/// Width times height if this is the start of an ordinary JPEG, not the lossless kind.
fn jpeg_area(head: &[u8]) -> Option<u64> {
    if !head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut at = 2;
    loop {
        let m = head.get(at..at + 4)?;
        if m[0] != 0xFF {
            return None;
        }
        match m[1] {
            // Fill bytes between markers.
            0xFF => at += 1,
            0xC0..=0xC2 => {
                let s = head.get(at + 5..at + 9)?;
                return Some(u16::from_be_bytes([s[0], s[1]]) as u64 * u16::from_be_bytes([s[2], s[3]]) as u64);
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF | 0xDA => return None,
            _ => at += 2 + u16::from_be_bytes([m[2], m[3]]) as usize,
        }
    }
}

/// Reads a RAW file's directories. `None` if it is not that kind of file at all.
pub(crate) fn read(path: &Path) -> io::Result<Option<Raw>> {
    let file = std::fs::File::open(path)?;
    let len = file.metadata()?.len();
    let mut r = Reader { file: io::BufReader::new(file), len, big_endian: false };
    let Some(head) = r.bytes(0, 8)? else { return Ok(None) };
    match &head[..4] {
        b"II\x2a\0" => {}
        b"MM\0\x2a" => r.big_endian = true,
        _ => return Ok(None),
    }
    let first = r.n32(&head[4..]) as u64;
    let (mut todo, mut seen, mut orientation) = (vec![first], HashSet::new(), 1);
    let mut best: Option<(u64, u64, u64)> = None;
    while let Some(at) = todo.pop() {
        if at == 0 || seen.len() >= DIRECTORIES || !seen.insert(at) {
            continue;
        }
        let Some(count) = r.bytes(at, 2)?.map(|b| r.n16(&b)).filter(|n| *n <= TAGS) else { continue };
        let Some(tags) = r.bytes(at + 2, count as u64 * 12)? else { continue };
        let (mut kind, mut strip, mut strip_len, mut thumb, mut thumb_len) = (0, None, None, None, None);
        for t in tags.chunks_exact(12) {
            let (id, form, n) = (r.n16(t), r.n16(&t[2..]), r.n32(&t[4..]));
            // One short or one long; anything else is a place to look for a list.
            let value = if form == 3 { r.n16(&t[8..]) as u32 } else { r.n32(&t[8..]) };
            let one = (n == 1).then_some(value as u64);
            match id {
                0x103 => kind = value,
                0x111 => strip = one,
                0x112 if at == first => orientation = value,
                0x117 => strip_len = one,
                0x201 => thumb = one,
                0x202 => thumb_len = one,
                0x14A if n == 1 => todo.push(value as u64),
                0x14A if (2..=DIRECTORIES as u32).contains(&n) => {
                    if let Some(list) = r.bytes(value as u64, n as u64 * 4)? {
                        todo.extend(list.chunks_exact(4).map(|b| r.n32(b) as u64));
                    }
                }
                _ => {}
            }
        }
        let strip = strip.zip(strip_len).filter(|_| kind == 6 || kind == 7);
        for (start, n) in [strip, thumb.zip(thumb_len)].into_iter().flatten() {
            if start.checked_add(n).is_none_or(|end| end > r.len) {
                continue;
            }
            let area = r.bytes(start, n.min(HEAD))?.and_then(|h| jpeg_area(&h));
            if let Some(area) = area.filter(|a| best.is_none_or(|b| *a > b.0)) {
                best = Some((area, start, n));
            }
        }
        if let Some(next) = r.bytes(at + 2 + count as u64 * 12, 4)? {
            todo.push(r.n32(&next) as u64);
        }
    }
    let jpeg = match best {
        Some((_, start, n)) => r.bytes(start, n)?,
        None => None,
    };
    Ok(Some(Raw { jpeg, orientation }))
}
