//! Takes place and camera details out of photos before they leave Basira, keeping the picture
//! itself. Only what is understood is cleaned; anything else is never passed on silently.

use crate::library::{FileRow, Kind};
use crate::previews::PreviewError;
use std::path::Path;

/// What can be done with a file when details must go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cleaning {
    /// A photo whose details can be removed.
    Can,
    /// A video, document or other file: sent as it is.
    AsItIs,
    /// A photo whose details cannot be removed yet, such as HEIC.
    Cannot,
}

/// Longest side of a "Smaller, faster" copy.
pub const SMALLER_SIDE: u32 = 2048;
const SMALLER_QUALITY: u8 = 85;
/// Quality of a full-size JPEG made from a TIFF, BMP or GIF.
const FULL_QUALITY: u8 = 92;

fn ending(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// Kinds whose bytes `clean` understands.
const IN_PLACE: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
/// Camera RAW: the JPEG inside is sent.
const RAW: [&str; 4] = ["cr2", "nef", "arw", "dng"];
/// Made into a full-size JPEG.
const REMADE: [&str; 5] = ["tif", "tiff", "bmp", "gif", "jfif"];

/// By kind and ending.
pub fn cleaning(row: &FileRow) -> Cleaning {
    if row.kind != Kind::Photo {
        return Cleaning::AsItIs;
    }
    let e = ending(&row.name);
    if IN_PLACE.contains(&e.as_str()) || RAW.contains(&e.as_str()) || REMADE.contains(&e.as_str()) {
        Cleaning::Can
    } else {
        Cleaning::Cannot
    }
}

/// The same picture without place, camera or other details. `None` if the bytes are not a
/// JPEG, PNG or WebP that is understood completely.
pub fn clean(bytes: &[u8]) -> Option<Vec<u8>> {
    std::panic::catch_unwind(|| {
        if bytes.starts_with(&[0xFF, 0xD8]) {
            clean_jpeg(bytes, None)
        } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            clean_png(bytes)
        } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
            clean_webp(bytes)
        } else {
            None
        }
    })
    .ok()
    .flatten()
}

/// A cleaned copy of the photo at `path`, and the new ending when its kind changed (a RAW or
/// TIFF becomes a JPEG). `None` when it cannot be cleaned.
pub fn clean_file(row: &FileRow, path: &Path) -> Option<(Vec<u8>, Option<&'static str>)> {
    let e = ending(&row.name);
    if IN_PLACE.contains(&e.as_str()) {
        return clean(&std::fs::read(path).ok()?).map(|b| (b, None));
    }
    if RAW.contains(&e.as_str()) {
        let raw = crate::raw::read(path).ok()??;
        return clean_jpeg(&raw.jpeg?, Some(raw.orientation)).map(|b| (b, Some("jpg")));
    }
    if REMADE.contains(&e.as_str()) {
        return crate::previews::make_jpeg(path, u32::MAX, FULL_QUALITY).ok().map(|b| (b, Some("jpg")));
    }
    None
}

/// A JPEG of the photo with its longest side at most 2048, quality 85, turned upright and
/// without any details.
pub fn smaller(path: &Path) -> Result<Vec<u8>, PreviewError> {
    crate::previews::make_jpeg(path, SMALLER_SIDE, SMALLER_QUALITY)
}

/// The EXIF orientation, 1 to 8, in these JPEG bytes. 1 if there is none.
fn orientation_of(bytes: &[u8]) -> u32 {
    exif::Reader::new()
        .read_from_container(&mut std::io::Cursor::new(bytes))
        .ok()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .filter(|o| (1..=8).contains(o))
        .unwrap_or(1)
}

/// An EXIF part holding only the orientation.
fn orientation_segment(orientation: u32) -> Vec<u8> {
    let mut s = vec![0xFF, 0xE1, 0, 0];
    s.extend(b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01");
    s.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, orientation as u8, 0, 0]);
    s.extend([0, 0, 0, 0]);
    let len = (s.len() - 2) as u16;
    s[2..4].copy_from_slice(&len.to_be_bytes());
    s
}

/// Keeps the picture data, the colour profile, the Adobe colour mark and the orientation.
/// Drops every other application part, comments and anything after the end of the picture.
fn clean_jpeg(bytes: &[u8], orientation: Option<u32>) -> Option<Vec<u8>> {
    let orientation = orientation.filter(|o| (1..=8).contains(o)).unwrap_or_else(|| orientation_of(bytes));
    let mut out = Vec::with_capacity(bytes.len());
    out.extend([0xFF, 0xD8]);
    if orientation != 1 {
        out.extend(orientation_segment(orientation));
    }
    let mut at = 2;
    let mut seen_frame = false;
    loop {
        // Fill bytes may come before a marker.
        while bytes.get(at) == Some(&0xFF) && bytes.get(at + 1) == Some(&0xFF) {
            at += 1;
        }
        if bytes.get(at) != Some(&0xFF) {
            return None;
        }
        let marker = *bytes.get(at + 1)?;
        match marker {
            0xD9 => {
                if !seen_frame {
                    return None;
                }
                out.extend([0xFF, 0xD9]);
                return Some(out);
            }
            // Markers without a length.
            0x01 | 0xD0..=0xD7 => {
                out.extend(&bytes[at..at + 2]);
                at += 2;
                continue;
            }
            0xD8 | 0x00 => return None,
            _ => {}
        }
        let len = u16::from_be_bytes([*bytes.get(at + 2)?, *bytes.get(at + 3)?]) as usize;
        if len < 2 {
            return None;
        }
        let end = at + 2 + len;
        let part = bytes.get(at..end)?;
        let payload = &part[4..];
        let keep = match marker {
            // APP2 colour profile, APP14 Adobe (needed to read the colours right).
            0xE2 => payload.starts_with(b"ICC_PROFILE\0"),
            0xEE => payload.starts_with(b"Adobe"),
            0xE0..=0xEF | 0xFE => false,
            0xC0..=0xCF if marker != 0xC4 && marker != 0xC8 && marker != 0xCC => {
                seen_frame = true;
                true
            }
            _ => true,
        };
        if keep {
            out.extend(part);
        }
        at = end;
        if marker == 0xDA {
            // The picture data runs until a marker that is not a restart or a stuffed zero.
            let start = at;
            loop {
                let ff = at + bytes.get(at..)?.iter().position(|&b| b == 0xFF)?;
                match *bytes.get(ff + 1)? {
                    0x00 | 0xD0..=0xD7 => at = ff + 2,
                    // A fill byte: the marker follows.
                    0xFF => at = ff + 1,
                    _ => {
                        out.extend(&bytes[start..ff]);
                        at = ff;
                        break;
                    }
                }
            }
        }
    }
}

/// Parts of a PNG that hold text, EXIF or XMP.
const PNG_DETAILS: [&[u8; 4]; 5] = [b"tEXt", b"zTXt", b"iTXt", b"eXIf", b"tIME"];

fn clean_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut out = bytes[..8].to_vec();
    let mut at = 8;
    loop {
        let len = u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?) as usize;
        let kind: &[u8; 4] = bytes.get(at + 4..at + 8)?.try_into().ok()?;
        let end = at.checked_add(12)?.checked_add(len)?;
        let chunk = bytes.get(at..end)?;
        if !PNG_DETAILS.contains(&kind) {
            out.extend(chunk);
        }
        at = end;
        if kind == b"IEND" {
            return Some(out);
        }
    }
}

/// Parts of a WebP that hold EXIF or XMP, and the header's marks for them.
const WEBP_EXIF: u8 = 0x08;
const WEBP_XMP: u8 = 0x04;

fn clean_webp(bytes: &[u8]) -> Option<Vec<u8>> {
    let size = u32::from_le_bytes(bytes.get(4..8)?.try_into().ok()?) as usize;
    let body = bytes.get(12..size.checked_add(8)?)?;
    let mut out = b"RIFF\0\0\0\0WEBP".to_vec();
    let mut at = 0;
    let mut has_picture = false;
    while at < body.len() {
        let kind: &[u8; 4] = body.get(at..at + 4)?.try_into().ok()?;
        let len = u32::from_le_bytes(body.get(at + 4..at + 8)?.try_into().ok()?) as usize;
        let padded = len.checked_add(len % 2)?;
        let end = at.checked_add(8)?.checked_add(padded)?;
        // The last chunk's padding may be missing.
        let chunk = body.get(at..end.min(body.len()))?;
        if chunk.len() < 8 + len {
            return None;
        }
        match kind {
            b"EXIF" | b"XMP " => {}
            b"VP8X" => {
                let mut c = chunk.to_vec();
                *c.get_mut(8)? &= !(WEBP_EXIF | WEBP_XMP);
                out.extend(c);
            }
            _ => {
                has_picture |= matches!(kind, b"VP8 " | b"VP8L" | b"ANMF");
                out.extend(chunk);
            }
        }
        if chunk.len() % 2 == 1 {
            out.push(0);
        }
        at = end;
    }
    if !has_picture {
        return None;
    }
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}
