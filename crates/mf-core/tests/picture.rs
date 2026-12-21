use image::{codecs::jpeg::JpegEncoder, GrayImage, RgbImage};
use mf_core::picture::open_for_ai;
use std::path::Path;

fn jpeg(path: &Path, w: u32, h: u32) {
    let img = RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 251) as u8, (y % 241) as u8, 90]));
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 85).encode_image(&img).unwrap();
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn large_jpeg_opens_small_but_not_too_small() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("big.jpg");
    jpeg(&p, 4000, 3000);
    assert_eq!(open_for_ai(&p, 640).unwrap().dimensions(), (1000, 750));
    assert_eq!(open_for_ai(&p, 1024).unwrap().dimensions(), (2000, 1500));
}
#[test]
fn small_jpeg_keeps_its_size() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("صورة.jpg");
    jpeg(&p, 500, 400);
    assert_eq!(open_for_ai(&p, 640).unwrap().dimensions(), (500, 400));
}
#[test]
fn other_kinds_still_open() {
    let d = tempfile::tempdir().unwrap();
    let png = d.path().join("a.png");
    RgbImage::new(300, 200).save(&png).unwrap();
    assert_eq!(open_for_ai(&png, 640).unwrap().dimensions(), (300, 200));
    let grey = d.path().join("grey.jpg");
    GrayImage::from_pixel(1600, 1200, image::Luma([77])).save(&grey).unwrap();
    let g = open_for_ai(&grey, 300).unwrap();
    assert_eq!((g.dimensions(), g.get_pixel(5, 5).0), ((400, 300), [77, 77, 77]));
}
#[test]
fn broken_or_missing_files_are_errors() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("broken.jpg");
    std::fs::write(&p, [0xFF, 0xD8, 0xFF, 0x00, 1, 2, 3]).unwrap();
    assert!(open_for_ai(&p, 640).is_err());
    assert!(open_for_ai(&d.path().join("none.jpg"), 640).is_err());
}

mod raw_file;
use mf_core::picture::{open_upright, raw_jpeg};
use raw_file::{jpeg_bytes, lossless, raw, Part};

#[test]
fn sideways_photo_opens_upright() {
    let d = tempfile::tempdir().unwrap();
    // Red on the left as stored. Orientation 6 is shown turned right, so red comes on top.
    let img = RgbImage::from_fn(400, 200, |x, _| if x < 200 { image::Rgb([250, 0, 0]) } else { image::Rgb([0, 0, 250]) });
    let p = d.path().join("side.jpg");
    std::fs::write(&p, raw_file::with_orientation(&jpeg_bytes(&img), 6)).unwrap();
    let up = open_upright(&p, 100).unwrap();
    assert_eq!(up.width() * 2, up.height());
    let top = up.get_pixel(up.width() / 2, up.height() / 8).0;
    let bottom = up.get_pixel(up.width() / 2, up.height() * 7 / 8).0;
    assert!(top[0] > 200 && top[2] < 60 && bottom[2] > 200 && bottom[0] < 60, "{top:?} {bottom:?}");
}
#[test]
fn raw_gives_its_largest_jpeg() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("IMG_1.CR2");
    let (small, large) = (jpeg_bytes(&RgbImage::new(160, 120)), jpeg_bytes(&RgbImage::new(1200, 800)));
    for big_endian in [false, true] {
        std::fs::write(&p, raw(big_endian, 1, &[Part::Strip(6, large.clone()), Part::Thumb(small.clone()), Part::Strip(6, lossless())])).unwrap();
        assert_eq!(raw_jpeg(&p).unwrap().unwrap(), large);
        std::fs::write(&p, raw(big_endian, 1, &[Part::Thumb(small.clone()), Part::Inside(Box::new(Part::Strip(7, large.clone())))])).unwrap();
        assert_eq!(raw_jpeg(&p).unwrap().unwrap(), large, "in a sub-directory");
    }
    assert_eq!(open_upright(&p, 200).unwrap().dimensions(), (300, 200));
}
#[test]
fn raw_sensor_data_is_not_a_picture() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.nef");
    std::fs::write(&p, raw(false, 1, &[Part::Strip(6, lossless())])).unwrap();
    assert_eq!(raw_jpeg(&p).unwrap(), None);
    assert!(matches!(open_upright(&p, 200), Err(image::ImageError::Unsupported(_))));
}
#[test]
fn broken_raw_offsets_are_safe() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("a.arw");
    let good = raw(false, 1, &[Part::Strip(6, jpeg_bytes(&RgbImage::new(64, 48)))]);
    let start = std::time::Instant::now();
    // Every number in the directory made huge, or pointing back to the directory itself.
    for at in (4..90.min(good.len() - 4)).step_by(2) {
        for bad in [u32::MAX, 8, 0x7FFF_FFFF] {
            let mut bytes = good.clone();
            bytes[at..at + 4].copy_from_slice(&bad.to_le_bytes());
            std::fs::write(&p, bytes).unwrap();
            let _ = raw_jpeg(&p);
        }
    }
    for len in 0..100 {
        std::fs::write(&p, &good[..len]).unwrap();
        let _ = raw_jpeg(&p);
    }
    assert!(start.elapsed().as_secs() < 5);
}
