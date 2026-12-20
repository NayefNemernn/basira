//! Opens pictures for the AI, no larger than it needs.

use image::{ImageError, ImageResult, RgbImage};
use jpeg_decoder::{Decoder, PixelFormat};
use std::io::{BufReader, Read};
use std::path::Path;

fn jpeg_error(e: jpeg_decoder::Error) -> ImageError {
    ImageError::Decoding(image::error::DecodingError::new(image::ImageFormat::Jpeg.into(), e))
}

/// Opens a picture as RGB with its shorter side at least `min_side` (unless the picture is
/// smaller). JPEGs are decoded directly at 1/2, 1/4 or 1/8 size, which is several times faster
/// than decoding all of a large photo. Other kinds are opened at full size.
pub fn open_for_ai(path: &Path, min_side: u16) -> ImageResult<RgbImage> {
    open_at_least(path, |w, h| (w.min(h), min_side as u32))
}

/// Opens a picture as RGB with its longer side at least `long_side` (unless the picture is
/// smaller), decoding JPEGs at reduced size like `open_for_ai`.
pub fn open_for_preview(path: &Path, long_side: u32) -> ImageResult<RgbImage> {
    open_at_least(path, |w, h| (w.max(h), long_side))
}

/// `side_and_target` gives the side to measure and the size it must reach.
fn open_at_least(path: &Path, side_and_target: impl Fn(u32, u32) -> (u32, u32)) -> ImageResult<RgbImage> {
    let mut file = BufReader::new(std::fs::File::open(path)?);
    let mut start = [0u8; 2];
    let is_jpeg = file.read_exact(&mut start).is_ok() && start == [0xFF, 0xD8];
    if is_jpeg {
        let mut decoder = Decoder::new(BufReader::new(std::fs::File::open(path)?));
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
    Ok(image::ImageReader::open(path)?.with_guessed_format()?.decode()?.into_rgb8())
}
