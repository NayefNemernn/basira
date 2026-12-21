//! Opens pictures for the AI, no larger than it needs.

use image::{ImageError, ImageResult, RgbImage};
use jpeg_decoder::{Decoder, PixelFormat};
use std::io::{BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::Path;

fn jpeg_error(e: jpeg_decoder::Error) -> ImageError {
    ImageError::Decoding(image::error::DecodingError::new(image::ImageFormat::Jpeg.into(), e))
}

/// Opens a picture as RGB with its shorter side at least `min_side` (unless the picture is
/// smaller). JPEGs are decoded directly at 1/2, 1/4 or 1/8 size, which is several times faster
/// than decoding all of a large photo. Other kinds are opened at full size.
pub fn open_for_ai(path: &Path, min_side: u16) -> ImageResult<RgbImage> {
    open_at_least(path, |w, h| (w.min(h), min_side as u32)).map(|(img, _)| img)
}

/// Like `open_for_ai`, also for camera RAW files, and turned the way it was taken.
pub fn open_upright(path: &Path, min_short_side: u16) -> ImageResult<RgbImage> {
    let (img, orientation) = open_at_least(path, |w, h| (w.min(h), min_short_side as u32))?;
    Ok(turn_upright(img, orientation))
}

/// The largest ordinary JPEG inside a camera RAW file, or `None` if it has none.
pub fn raw_jpeg(path: &Path) -> std::io::Result<Option<Vec<u8>>> {
    Ok(crate::raw::read(path)?.and_then(|r| r.jpeg))
}

/// Opens a picture as RGB with its longer side at least `long_side` (unless the picture is
/// smaller), decoding JPEGs at reduced size like `open_for_ai`. Not turned yet: the EXIF
/// orientation comes with it, so the picture can be shrunk before it is turned.
pub(crate) fn open_for_preview(path: &Path, long_side: u32) -> ImageResult<(RgbImage, u32)> {
    open_at_least(path, |w, h| (w.max(h), long_side))
}

/// `side_and_target` gives the side to measure and the size it must reach.
fn open_at_least(path: &Path, side_and_target: impl Fn(u32, u32) -> (u32, u32)) -> ImageResult<(RgbImage, u32)> {
    if crate::raw::is_raw_name(path) {
        if let Some(raw) = crate::raw::read(path)? {
            let Some(jpeg) = raw.jpeg else {
                let kind = image::error::ImageFormatHint::Name("camera RAW without a picture inside".into());
                return Err(ImageError::Unsupported(kind.into()));
            };
            return Ok((decode(Cursor::new(jpeg), side_and_target)?, raw.orientation));
        }
    }
    Ok((decode(BufReader::new(std::fs::File::open(path)?), side_and_target)?, orientation(path)))
}

fn decode(mut file: impl Read + Seek + std::io::BufRead, side_and_target: impl Fn(u32, u32) -> (u32, u32)) -> ImageResult<RgbImage> {
    let mut start = [0u8; 2];
    let is_jpeg = file.read_exact(&mut start).is_ok() && start == [0xFF, 0xD8];
    file.seek(SeekFrom::Start(0))?;
    if is_jpeg {
        let mut decoder = Decoder::new(&mut file);
        decoder.read_info().map_err(jpeg_error)?;
        let info = decoder.info().ok_or_else(|| jpeg_error(jpeg_decoder::Error::Format("no size".into())))?;
        // The decoder keeps both sides at least as large as asked, so ask for the shape of the picture.
        let (w, h) = (info.width as u32, info.height as u32);
        let (side, target) = side_and_target(w, h);
        let side = side.max(1);
        let want = |s: u32| ((s as u64 * target as u64).div_ceil(side as u64)).min(u16::MAX as u64) as u16;
        let format = info.pixel_format;
        if matches!(format, PixelFormat::RGB24 | PixelFormat::L8) {
            let (w, h) = decoder.scale(want(w), want(h)).map_err(jpeg_error)?;
            let pixels = decoder.decode().map_err(jpeg_error)?;
            let rgb = match format {
                PixelFormat::L8 => pixels.iter().flat_map(|&v| [v, v, v]).collect(),
                _ => pixels,
            };
            return RgbImage::from_raw(w as u32, h as u32, rgb)
                .ok_or_else(|| jpeg_error(jpeg_decoder::Error::Format("wrong pixel count".into())));
        }
    }
    // Printing colours (CMYK), 16-bit and non-JPEG pictures: the full decoder handles these.
    // The kind is read from the file's first bytes, so a PNG named .jpg still opens.
    file.seek(SeekFrom::Start(0))?;
    Ok(image::ImageReader::new(file).with_guessed_format()?.decode()?.into_rgb8())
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

pub(crate) fn turn_upright(img: RgbImage, orientation: u32) -> RgbImage {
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
