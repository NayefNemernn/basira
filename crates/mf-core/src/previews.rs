//! Small previews for the rows and grids, and larger covers for the photo screen.

use crate::picture::open_for_preview;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{ImageError, RgbImage};
use std::io::{BufReader, Read};
use std::path::Path;

/// Long side of a small preview, in pixels.
pub const SMALL_SIDE: u32 = 384;
/// Long side of a cover.
pub const COVER_SIDE: u32 = 1920;

#[derive(Debug)]
pub enum PreviewError {
    /// A kind of picture the app cannot open yet.
    Unsupported,
    Damaged(String),
    /// The file is no longer there.
    Gone,
}

pub fn make_small(path: &Path) -> Result<Vec<u8>, PreviewError> {
    make(path, SMALL_SIDE, 72)
}

pub fn make_cover(path: &Path) -> Result<Vec<u8>, PreviewError> {
    make(path, COVER_SIDE, 80)
}

fn make(path: &Path, long: u32, quality: u8) -> Result<Vec<u8>, PreviewError> {
    if !path.is_file() {
        return Err(PreviewError::Gone);
    }
    // A damaged file must never stop the app, even if a decoder panics on it.
    let opened = std::panic::catch_unwind(|| open_for_preview(path, long))
        .map_err(|_| PreviewError::Damaged("the picture could not be decoded".into()))?;
    let img = match opened {
        Ok(img) => img,
        Err(ImageError::Unsupported(_)) => return Err(PreviewError::Unsupported),
        Err(ImageError::IoError(e)) if e.kind() == std::io::ErrorKind::NotFound => return Err(PreviewError::Gone),
        Err(e) => return Err(PreviewError::Damaged(e.to_string())),
    };
    let img = turn_upright(shrink(img, long), orientation(path));
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, quality)
        .encode_image(&img)
        .map_err(|e| PreviewError::Damaged(e.to_string()))?;
    Ok(out)
}

/// Makes the long side `long` pixels. Smaller pictures are kept as they are.
fn shrink(img: RgbImage, long: u32) -> RgbImage {
    let (w, h) = img.dimensions();
    let big = w.max(h);
    if big <= long {
        return img;
    }
    let scale = |s: u32| ((s as u64 * long as u64 + big as u64 / 2) / big as u64).max(1) as u32;
    image::imageops::resize(&img, scale(w), scale(h), FilterType::Triangle)
}

/// The EXIF orientation, 1 to 8, or 1 if there is none.
fn orientation(path: &Path) -> u32 {
    let Ok(file) = std::fs::File::open(path) else { return 1 };
    let mut reader = BufReader::new(file.take(256 * 1024));
    exif::Reader::new()
        .read_from_container(&mut reader)
        .ok()
        .and_then(|e| e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).and_then(|f| f.value.get_uint(0)))
        .unwrap_or(1)
}

fn turn_upright(img: RgbImage, orientation: u32) -> RgbImage {
    use image::imageops::{flip_horizontal, flip_vertical, rotate180, rotate270, rotate90};
    match orientation {
        2 => flip_horizontal(&img),
        3 => rotate180(&img),
        4 => flip_vertical(&img),
        5 => flip_horizontal(&rotate90(&img)),
        6 => rotate90(&img),
        7 => flip_horizontal(&rotate270(&img)),
        8 => rotate270(&img),
        _ => img,
    }
}
