//! Removing place and camera details from photos, keeping the picture.
use mf_core::chosen::{resolve, What};
use mf_core::clean::{clean, cleaning, Cleaning};
use mf_core::copies::copy_to_folder;
use mf_core::library::{DateSource, FileRow, Kind, Library, State};
use std::sync::atomic::AtomicBool;

const SECRET: &[u8] = b"Secret Base 42";

fn picture() -> image::RgbImage {
    image::RgbImage::from_fn(40, 24, |x, y| image::Rgb([(x * 6) as u8, (y * 10) as u8, ((x + y) * 3) as u8]))
}
fn plain_jpeg() -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 90).encode_image(&picture()).unwrap();
    out
}
/// EXIF, big-endian, with orientation 6 and a GPS part holding a latitude reference and the secret.
fn exif_tiff() -> Vec<u8> {
    let mut t = b"MM\0\x2a\0\0\0\x08".to_vec();
    t.extend([0, 2]);
    t.extend([0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]);
    t.extend([0x88, 0x25, 0, 4, 0, 0, 0, 1, 0, 0, 0, 38]);
    t.extend([0, 0, 0, 0]);
    // The GPS part, at 38: the latitude reference, and a text naming the place.
    let text_at = 38 + 2 + 24 + 4;
    t.extend([0, 2]);
    t.extend([0x00, 0x01, 0, 2, 0, 0, 0, 2, b'N', 0, 0, 0]);
    let n = SECRET.len() as u8 + 1;
    t.extend([0x00, 0x1c, 0, 7, 0, 0, 0, n, 0, 0, 0, text_at]);
    t.extend([0, 0, 0, 0]);
    t.extend(SECRET);
    t.push(0);
    t
}
fn segment(marker: u8, payload: &[u8]) -> Vec<u8> {
    let mut s = vec![0xFF, marker];
    s.extend(((payload.len() + 2) as u16).to_be_bytes());
    s.extend(payload);
    s
}
/// A JPEG with place details, a comment and a hidden video after its end.
fn detailed_jpeg() -> Vec<u8> {
    let plain = plain_jpeg();
    let mut out = plain[..2].to_vec();
    let mut exif = b"Exif\0\0".to_vec();
    exif.extend(exif_tiff());
    out.extend(segment(0xE1, &exif));
    out.extend(segment(0xE1, &[b"http://ns.adobe.com/xap/1.0/\0".as_slice(), SECRET].concat()));
    out.extend(segment(0xFE, SECRET));
    out.extend(&plain[2..]);
    out.extend(b"ftypmp42 hidden video ");
    out.extend(SECRET);
    out
}
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}
fn exif_of(bytes: &[u8]) -> Option<exif::Exif> {
    exif::Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)).ok()
}

#[test]
fn jpeg_loses_place_but_not_direction() {
    let original = detailed_jpeg();
    let e = exif_of(&original).unwrap();
    assert!(e.get_field(exif::Tag::GPSLatitudeRef, exif::In::PRIMARY).is_some(), "the test photo has a place");
    let cleaned = clean(&original).unwrap();
    assert!(!contains(&cleaned, SECRET));
    let e = exif_of(&cleaned).unwrap();
    assert!(e.get_field(exif::Tag::GPSLatitudeRef, exif::In::PRIMARY).is_none());
    assert_eq!(e.get_field(exif::Tag::Orientation, exif::In::PRIMARY).unwrap().value.get_uint(0), Some(6));
    assert_eq!(e.fields().count(), 1, "only the direction is left");
}

#[test]
fn jpeg_pixels_are_identical() {
    let original = detailed_jpeg();
    let cleaned = clean(&original).unwrap();
    let a = image::load_from_memory(&original).unwrap().into_rgb8();
    let b = image::load_from_memory(&cleaned).unwrap().into_rgb8();
    assert!(a == b);
    // A JPEG without details stays a JPEG, and the same picture.
    let plain = clean(&plain_jpeg()).unwrap();
    assert!(image::load_from_memory(&plain).unwrap().into_rgb8() == image::load_from_memory(&plain_jpeg()).unwrap().into_rgb8());
}

#[test]
fn hidden_video_after_the_picture_is_cut() {
    let cleaned = clean(&detailed_jpeg()).unwrap();
    assert!(cleaned.ends_with(&[0xFF, 0xD9]));
    assert!(!contains(&cleaned, b"hidden video"));
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut c = !0u32;
    for &b in bytes {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}
fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let mut c = (data.len() as u32).to_be_bytes().to_vec();
    c.extend(kind);
    c.extend(data);
    c.extend(crc32(&[kind.as_slice(), data].concat()).to_be_bytes());
    c
}

#[test]
fn png_and_webp_lose_text_and_exif() {
    // PNG: text, international text and EXIF go in before the end.
    let mut plain = Vec::new();
    picture().write_to(&mut std::io::Cursor::new(&mut plain), image::ImageFormat::Png).unwrap();
    let end = plain.len() - 12;
    let mut png = plain[..end].to_vec();
    png.extend(png_chunk(b"tEXt", &[b"Location\0".as_slice(), SECRET].concat()));
    png.extend(png_chunk(b"iTXt", &[b"XML:com.adobe.xmp\0\0\0\0\0".as_slice(), SECRET].concat()));
    png.extend(png_chunk(b"eXIf", &exif_tiff()));
    png.extend(&plain[end..]);
    png.extend(SECRET);
    assert!(image::load_from_memory(&png).is_ok(), "the test PNG is valid");
    let cleaned = clean(&png).unwrap();
    assert!(!contains(&cleaned, SECRET));
    assert!(image::load_from_memory(&cleaned).unwrap().into_rgb8() == picture());

    // WebP with an extended header that says it holds EXIF and XMP.
    let mut simple = Vec::new();
    image::codecs::webp::WebPEncoder::new_lossless(&mut simple).encode(picture().as_raw(), 40, 24, image::ExtendedColorType::Rgb8).unwrap();
    let vp8l = &simple[12..];
    let mut body = b"WEBP".to_vec();
    let mut vp8x = vec![b'V', b'P', b'8', b'X', 10, 0, 0, 0, 0x08 | 0x04, 0, 0, 0];
    vp8x.extend(&(39u32).to_le_bytes()[..3]);
    vp8x.extend(&(23u32).to_le_bytes()[..3]);
    body.extend(vp8x);
    body.extend(vp8l);
    let tiff = exif_tiff();
    body.extend(b"EXIF");
    body.extend((tiff.len() as u32).to_le_bytes());
    body.extend(&tiff);
    if tiff.len() % 2 == 1 { body.push(0); }
    let xmp = [b"<x:xmpmeta>".as_slice(), SECRET].concat();
    body.extend(b"XMP ");
    body.extend((xmp.len() as u32).to_le_bytes());
    body.extend(&xmp);
    if xmp.len() % 2 == 1 { body.push(0); }
    let mut webp = b"RIFF".to_vec();
    webp.extend((body.len() as u32).to_le_bytes());
    webp.extend(body);
    assert!(contains(&webp, SECRET));
    let cleaned = clean(&webp).unwrap();
    assert!(!contains(&cleaned, SECRET));
    assert_eq!(cleaned[20] & 0x0C, 0, "the header no longer says EXIF or XMP");
    assert_eq!(u32::from_le_bytes(cleaned[4..8].try_into().unwrap()) as usize, cleaned.len() - 8);
    assert!(image::load_from_memory(&cleaned).unwrap().into_rgb8() == picture());
}

#[test]
fn damaged_or_unknown_gives_none() {
    let jpeg = detailed_jpeg();
    assert!(clean(&jpeg[..jpeg.len() / 2]).is_none(), "cut off");
    assert!(clean(b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").is_none(), "HEIC");
    assert!(clean(&[]).is_none());
    assert!(clean(&[0xFF, 0xD8, 0xFF]).is_none());
    assert!(clean(b"RIFF\xff\xff\xff\xffWEBPVP8X").is_none());
    // Nothing panics on any cut of any kind.
    let mut png = Vec::new();
    picture().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    for bytes in [&jpeg, &png] {
        for cut in 0..bytes.len() {
            let _ = clean(&bytes[..cut]);
        }
    }
}

fn row(name: &str, kind: Kind) -> FileRow {
    FileRow { key: 1, root: 1, rel: name.into(), name: name.into(), kind, size: 1, taken_at: 0, date_source: DateSource::File, state: State::Ok }
}

#[test]
fn kinds_are_told_apart() {
    assert_eq!(cleaning(&row("a.JPG", Kind::Photo)), Cleaning::Can);
    assert_eq!(cleaning(&row("a.png", Kind::Photo)), Cleaning::Can);
    assert_eq!(cleaning(&row("a.CR2", Kind::Photo)), Cleaning::Can);
    assert_eq!(cleaning(&row("a.tiff", Kind::Photo)), Cleaning::Can);
    assert_eq!(cleaning(&row("a.HEIC", Kind::Photo)), Cleaning::Cannot);
    assert_eq!(cleaning(&row("a.cr3", Kind::Photo)), Cleaning::Cannot);
    assert_eq!(cleaning(&row("a.mp4", Kind::Video)), Cleaning::AsItIs);
    assert_eq!(cleaning(&row("a.pdf", Kind::Document)), Cleaning::AsItIs);
}

#[test]
fn folder_copy_leaves_out_what_cannot_be_cleaned() {
    let d = tempfile::tempdir().unwrap();
    let root = d.path().join("Archive");
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("a.jpg"), detailed_jpeg()).unwrap();
    std::fs::write(root.join("b.heic"), b"\0\0\0\x18ftypheic").unwrap();
    std::fs::write(root.join("c.mp4"), SECRET).unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    let id = lib.add_root(&root, None).unwrap();
    mf_core::scan::list(&mut lib, id, &AtomicBool::new(false), &|_| {}).unwrap();
    let mut c = resolve(&lib, &What::Folder { root: id, rel: String::new() }).unwrap();
    c.title = "Clean".into();
    let out = d.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let done = copy_to_folder(&mut lib, &c, &out, true, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!((done.copied, done.left_out, done.failed), (2, 1, 0));
    assert!(!done.folder.join("b.heic").exists());
    assert!(!contains(&std::fs::read(done.folder.join("a.jpg")).unwrap(), SECRET));
    assert_eq!(std::fs::read(done.folder.join("c.mp4")).unwrap(), SECRET, "videos go as they are");
    // Without cleaning, everything goes as it is.
    let c2 = c.clone();
    let done = copy_to_folder(&mut lib, &c2, &out, false, &AtomicBool::new(false), &mut |_, _| {}).unwrap();
    assert_eq!((done.copied, done.left_out), (3, 0));
    assert!(contains(&std::fs::read(done.folder.join("a.jpg")).unwrap(), SECRET));
}
