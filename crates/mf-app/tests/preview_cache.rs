use mf_app::preview_cache::{PreviewCache, KEEP};
use mf_core::library::{DateSource, Entry, Kind, Library};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const PASSWORD: &str = "test pass";

fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([x as u8, y as u8, 90]));
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
    out.into_inner()
}
/// A library with `n` photos that all have a preview.
fn library(n: usize) -> (tempfile::TempDir, PathBuf, Vec<i64>) {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.db");
    let mut lib = Library::create(&path, PASSWORD).unwrap();
    lib.add_root(Path::new("/a"), None).unwrap();
    let entries: Vec<Entry> = (0..n).map(|i| Entry { root: 1, rel: format!("p{i}.jpg"), kind: Kind::Photo, size: 1, modified: i as i64, taken_at: i as i64, date_source: DateSource::File, cloud_only: false, text: String::new() }).collect();
    let keys = lib.upsert(&entries).unwrap();
    let small = jpeg(384, 256);
    for k in &keys { lib.put_preview(*k, &small).unwrap(); }
    (d, path, keys)
}
fn wait(cache: &mut PreviewCache, key: i64, w: u32, h: u32) -> Option<slint::Image> { wait_up_to(10, cache, key, w, h) }
fn wait_up_to(secs: u64, cache: &mut PreviewCache, key: i64, w: u32, h: u32) -> Option<slint::Image> {
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(secs) {
        cache.collect();
        if let Some(img) = cache.get(key, w, h) { return Some(img); }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

#[test]
fn cache_returns_exact_size() {
    let (_d, path, keys) = library(1);
    let mut cache = PreviewCache::new(path, PASSWORD.into(), 2);
    assert!(cache.get(keys[0], 213, 112).is_none(), "nothing is ready at once");
    let img = wait(&mut cache, keys[0], 213, 112).expect("the preview arrives");
    assert_eq!((img.size().width, img.size().height), (213, 112));
}
#[test]
fn cache_keeps_at_most_100() {
    let (_d, path, keys) = library(KEEP + 30);
    let mut cache = PreviewCache::new(path, PASSWORD.into(), 2);
    for k in &keys { wait(&mut cache, *k, 40, 30).unwrap(); }
    cache.collect();
    assert_eq!(KEEP, 100);
    assert!(cache.len() <= KEEP, "{}", cache.len());
}
#[test]
fn missing_preview_is_none_not_panic() {
    let (_d, path, keys) = library(1);
    let mut cache = PreviewCache::new(path.clone(), PASSWORD.into(), 1);
    // Waits a while for something that must never come; a real preview takes a few milliseconds.
    assert!(wait_up_to(2, &mut cache, keys[0] + 99, 50, 50).is_none());
    // A wrong password gives nothing, never a panic.
    let mut wrong = PreviewCache::new(path, "wrong".into(), 1);
    assert!(wait_up_to(2, &mut wrong, keys[0], 50, 50).is_none());
}
#[test]
fn whole_picture_keeps_its_shape() {
    let (_d, path, keys) = library(1);
    let mut cache = PreviewCache::new(path, PASSWORD.into(), 1);
    let start = Instant::now();
    let img = loop {
        cache.collect();
        if let Some(img) = cache.get_whole(keys[0], 400, 400) { break img; }
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(5));
    };
    assert_eq!((img.size().width, img.size().height), (400, 267), "fits inside, not cropped");
}
#[test]
fn a_tile_knows_the_shape_of_the_whole_picture() {
    let (_d, path, keys) = library(1);
    let mut cache = PreviewCache::new(path, PASSWORD.into(), 1);
    wait(&mut cache, keys[0], 100, 100).unwrap();
    let (img, shape) = cache.get_shaped(keys[0], 100, 100, None).unwrap();
    assert_eq!((img.size().width, img.size().height), (100, 100));
    assert!((shape.0 / shape.1 - 1.5).abs() < 0.02, "{shape:?}");
}
#[test]
fn a_tile_is_cropped_around_the_face() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.db");
    let mut lib = Library::create(&path, PASSWORD).unwrap();
    lib.add_root(std::path::Path::new("/a"), None).unwrap();
    let key = lib.upsert(&[Entry { root: 1, rel: "tall.jpg".into(), kind: Kind::Photo, size: 1, modified: 1, taken_at: 1, date_source: DateSource::File, cloud_only: false, text: String::new() }]).unwrap()[0];
    // White at the top, black below.
    let img = image::RgbImage::from_fn(300, 600, |_, y| image::Rgb([if y < 150 { 255 } else { 0 }; 3]));
    let mut jpeg = Vec::new();
    img.write_to(&mut std::io::Cursor::new(&mut jpeg), image::ImageFormat::Jpeg).unwrap();
    lib.put_preview(key, &jpeg).unwrap();
    let mut cache = PreviewCache::new(path, PASSWORD.into(), 1);
    let mut light = |face| {
        let start = Instant::now();
        loop {
            cache.collect();
            if let Some((img, _)) = cache.get_shaped(key, 100, 50, face) { break img.to_rgb8().unwrap().as_slice()[2550].r; }
            assert!(start.elapsed().as_secs() < 10);
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    assert!(light(None) < 30);
    assert!(light(Some([0.4, 0.05, 0.2, 0.1])) > 220);
}
