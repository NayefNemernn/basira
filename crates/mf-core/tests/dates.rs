use mf_core::dates::{best_date, date_in_name, date_inside};
use mf_core::library::DateSource;

/// A tiny JPEG holding only an EXIF block with DateTimeOriginal and, if given, its offset.
fn jpeg_with_exif(date: &str, offset: Option<&str>) -> Vec<u8> {
    let mut tiff: Vec<u8> = b"MM\0\x2a\0\0\0\x08".to_vec();
    let entry = |tag: u16, kind: u16, count: u32, value: u32| {
        [tag.to_be_bytes().to_vec(), kind.to_be_bytes().to_vec(), count.to_be_bytes().to_vec(), value.to_be_bytes().to_vec()].concat()
    };
    // IFD0 at 8: one entry pointing to the Exif IFD at 26.
    tiff.extend(1u16.to_be_bytes());
    tiff.extend(entry(0x8769, 4, 1, 26));
    tiff.extend(0u32.to_be_bytes());
    // Exif IFD at 26.
    let n: u16 = if offset.is_some() { 2 } else { 1 };
    let data_at = 26 + 2 + 12 * n as u32 + 4;
    tiff.extend(n.to_be_bytes());
    tiff.extend(entry(0x9003, 2, 20, data_at));
    if offset.is_some() {
        tiff.extend(entry(0x9011, 2, 7, data_at + 20));
    }
    tiff.extend(0u32.to_be_bytes());
    tiff.extend(date.as_bytes());
    tiff.push(0);
    if let Some(o) = offset {
        tiff.extend(o.as_bytes());
        tiff.push(0);
    }
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
    jpeg.extend(((app1.len() + 2) as u16).to_be_bytes());
    jpeg.extend(app1);
    jpeg.extend([0xFF, 0xD9]);
    jpeg
}
fn file(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("p.jpg");
    std::fs::write(&p, bytes).unwrap();
    (d, p)
}
const JUNE_14_2019_1030: i64 = 1_560_508_200;

#[test]
fn exif_date_is_read() {
    let (_d, p) = file(&jpeg_with_exif("2019:06:14 10:30:00", None));
    assert_eq!(date_inside(&p), Some(JUNE_14_2019_1030));
}
#[test]
fn exif_offset_is_used() {
    let (_d, p) = file(&jpeg_with_exif("2019:06:14 10:30:00", Some("+03:00")));
    assert_eq!(date_inside(&p), Some(JUNE_14_2019_1030 - 3 * 3600));
}
#[test]
fn names_with_dates() {
    let day = |t: i64| t.div_euclid(86_400);
    for name in ["IMG_20190614_103000.jpg", "IMG-20190614-WA0001.jpg", "Screenshot 2019-06-14 at 10.30.00.png", "2019-06-14 10.30.00.jpg", "VID_20190614.mp4", "تخريج 2019-06-14.jpg"] {
        let got = date_in_name(name).unwrap_or_else(|| panic!("{name}"));
        assert_eq!(day(got), day(JUNE_14_2019_1030), "{name}");
    }
    assert_eq!(date_in_name("IMG_20190614_103000.jpg"), Some(JUNE_14_2019_1030));
}
#[test]
fn impossible_names_are_ignored() {
    for name in ["IMG_20191399.jpg", "1234567890.jpg", "IMG_0001.JPG", "18000101.jpg", "21990101.jpg", "photo.jpg"] {
        assert_eq!(date_in_name(name), None, "{name}");
    }
}
#[test]
fn priority_inside_then_name_then_file() {
    let (_d, p) = file(&jpeg_with_exif("2019:06:14 10:30:00", None));
    assert_eq!(best_date(&p, "IMG_20200101_000000.jpg", 5), (JUNE_14_2019_1030, DateSource::Inside));
    let (_d2, plain) = file(b"not a picture");
    assert_eq!(best_date(&plain, "IMG_20190614_103000.jpg", 5), (JUNE_14_2019_1030, DateSource::Name));
    assert_eq!(best_date(&plain, "photo.jpg", 5), (5, DateSource::File));
}
#[test]
fn broken_exif_never_panics() {
    let good = jpeg_with_exif("2019:06:14 10:30:00", None);
    for bytes in [good[..20].to_vec(), vec![0xFF, 0xD8, 0xFF, 0xE1, 0xFF, 0xFF, 1, 2, 3], vec![], (0..5000u32).map(|i| (i * 7919 % 256) as u8).collect()] {
        let (_d, p) = file(&bytes);
        assert_eq!(date_inside(&p), None);
    }
    let (_d, p) = file(&jpeg_with_exif("0000:00:00 00:00:00", None));
    assert_eq!(date_inside(&p), None, "an empty camera date is no date");
}
