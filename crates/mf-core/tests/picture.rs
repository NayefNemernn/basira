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
