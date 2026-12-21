use image::{ImageFormat, RgbImage};
use mf_core::library::{DateSource, Entry, Kind, KindFilter, Library, State};
use mf_core::previews::{make_cover, make_small, PreviewError};
use std::path::{Path, PathBuf};

fn picture(w: u32, h: u32) -> RgbImage {
    RgbImage::from_fn(w, h, |x, y| image::Rgb([(x * 255 / w) as u8, (y * 255 / h) as u8, (((x / 200) + (y / 150)) % 2 * 160) as u8]))
}
fn save(dir: &Path, name: &str, img: &RgbImage, format: ImageFormat) -> PathBuf {
    let p = dir.join(name);
    img.save_with_format(&p, format).unwrap();
    p
}
fn size_of(jpeg: &[u8]) -> (u32, u32) {
    let img = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).unwrap();
    (img.width(), img.height())
}
/// Puts an EXIF block with only an orientation into a JPEG, right after its start marker.
fn with_orientation(jpeg: &[u8], orientation: u16) -> Vec<u8> {
    let mut tiff = b"MM\0\x2a\0\0\0\x08".to_vec();
    tiff.extend(1u16.to_be_bytes());
    tiff.extend(0x0112u16.to_be_bytes());
    tiff.extend(3u16.to_be_bytes());
    tiff.extend(1u32.to_be_bytes());
    tiff.extend(orientation.to_be_bytes());
    tiff.extend([0, 0]);
    tiff.extend(0u32.to_be_bytes());
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&jpeg[2..]);
    out
}

#[test]
fn small_preview_is_small() {
    let d = tempfile::tempdir().unwrap();
    let p = save(d.path(), "big.jpg", &picture(4000, 3000), ImageFormat::Jpeg);
    let small = make_small(&p).unwrap();
    assert_eq!(size_of(&small), (384, 288));
    assert!((4_000..=40_000).contains(&small.len()), "{} bytes", small.len());
    assert_eq!(size_of(&make_cover(&p).unwrap()), (1920, 1440));
}
#[test]
fn small_pictures_are_not_enlarged() {
    let d = tempfile::tempdir().unwrap();
    let p = save(d.path(), "tiny.png", &picture(120, 80), ImageFormat::Png);
    assert_eq!(size_of(&make_small(&p).unwrap()), (120, 80));
}
#[test]
fn orientation_is_applied() {
    let d = tempfile::tempdir().unwrap();
    let plain = save(d.path(), "plain.jpg", &picture(400, 200), ImageFormat::Jpeg);
    let turned = d.path().join("turned.jpg");
    std::fs::write(&turned, with_orientation(&std::fs::read(&plain).unwrap(), 6)).unwrap();
    assert_eq!(size_of(&make_small(&turned).unwrap()), (192, 384));
    std::fs::write(&turned, with_orientation(&std::fs::read(&plain).unwrap(), 3)).unwrap();
    assert_eq!(size_of(&make_small(&turned).unwrap()), (384, 192));
}
#[test]
fn other_types_work() {
    let d = tempfile::tempdir().unwrap();
    let img = picture(500, 300);
    for (name, f) in [("a.png", ImageFormat::Png), ("a.webp", ImageFormat::WebP), ("a.gif", ImageFormat::Gif), ("a.bmp", ImageFormat::Bmp), ("a.tiff", ImageFormat::Tiff)] {
        let p = save(d.path(), name, &img, f);
        assert_eq!(size_of(&make_small(&p).unwrap()), (384, 230), "{name}");
    }
    // A PNG with a .jpg name, as happens with files saved from messaging apps.
    let wrong = d.path().join("really png.jpg");
    std::fs::copy(d.path().join("a.png"), &wrong).unwrap();
    assert!(make_small(&wrong).is_ok());
}
#[test]
fn damaged_and_unsupported_are_errors() {
    let d = tempfile::tempdir().unwrap();
    let good = std::fs::read(save(d.path(), "g.jpg", &picture(800, 600), ImageFormat::Jpeg)).unwrap();
    let cut = d.path().join("cut.jpg");
    std::fs::write(&cut, &good[..good.len() / 3]).unwrap();
    assert!(matches!(make_small(&cut), Err(PreviewError::Damaged(_))), "{:?}", make_small(&cut));
    let heic = d.path().join("phone.heic");
    std::fs::write(&heic, b"\0\0\0\x18ftypheic\0\0\0\0mif1heic").unwrap();
    assert!(matches!(make_small(&heic), Err(PreviewError::Unsupported)), "{:?}", make_small(&heic));
    assert!(matches!(make_small(&d.path().join("missing.jpg")), Err(PreviewError::Gone)));
    for bytes in [vec![], vec![0xFF, 0xD8], vec![0xFF, 0xD8, 0xFF, 0xC0, 0, 17, 8, 0xFF, 0xFF, 0xFF, 0xFF, 3], (0..3000u32).map(|i| (i * 31 % 256) as u8).collect()] {
        let p = d.path().join("junk.jpg");
        std::fs::write(&p, bytes).unwrap();
        assert!(make_small(&p).is_err());
    }
}

fn entry(rel: &str, taken_at: i64) -> Entry {
    Entry { root: 1, rel: rel.into(), kind: mf_core::scan::kind_of(rel), size: 1, modified: 1, taken_at, date_source: DateSource::File, cloud_only: false, text: String::new() }
}
#[test]
fn stored_previews_are_encrypted() {
    let d = tempfile::tempdir().unwrap();
    let db = d.path().join("lib.db");
    let jpeg = make_small(&save(d.path(), "p.jpg", &picture(600, 400), ImageFormat::Jpeg)).unwrap();
    assert_eq!(&jpeg[..4], [0xFF, 0xD8, 0xFF, 0xE0]);
    let mut lib = Library::create(&db, "test pass").unwrap();
    lib.add_root(Path::new("/a"), None).unwrap();
    let key = lib.upsert(&[entry("p.jpg", 1)]).unwrap()[0];
    lib.put_preview(key, &jpeg).unwrap();
    lib.put_cover(key, b"cover bytes").unwrap();
    assert_eq!(lib.preview(key).unwrap().as_deref(), Some(&jpeg[..]));
    assert_eq!(lib.cover(key).unwrap().as_deref(), Some(&b"cover bytes"[..]));
    assert_eq!(lib.preview(key + 1).unwrap(), None);
    for end in ["", "-wal"] {
        let raw = std::fs::read(d.path().join(format!("lib.db{end}"))).unwrap_or_default();
        assert!(!raw.windows(4).any(|w| w == [0xFF, 0xD8, 0xFF, 0xE0]), "lib.db{end}");
        assert!(!raw.windows(11).any(|w| w == b"cover bytes"), "lib.db{end}");
    }
}
#[test]
fn needs_preview_skips_done_failed_offline() {
    let d = tempfile::tempdir().unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    lib.add_root(Path::new("/a"), None).unwrap();
    lib.add_root(Path::new("/b"), None).unwrap();
    let mut far = entry("far.jpg", 9);
    far.root = 2;
    let mut cloud = entry("cloud.jpg", 8);
    cloud.cloud_only = true;
    let keys = lib.upsert(&[entry("old.jpg", 1), entry("new.jpg", 5), entry("done.jpg", 3), entry("bad.jpg", 4), entry("clip.mp4", 6), far, cloud]).unwrap();
    lib.put_preview(keys[2], b"x").unwrap();
    lib.set_state(keys[3], State::Failed).unwrap();
    lib.set_root_online(2, false, Path::new("/b")).unwrap();
    let names: Vec<String> = lib.needs_preview(10).unwrap().into_iter().map(|r| r.name).collect();
    assert_eq!(names, ["new.jpg", "old.jpg"]);
    assert_eq!(lib.needs_preview(1).unwrap().len(), 1);
    assert_eq!(lib.search("new", KindFilter::Only(Kind::Photo), 1).unwrap().len(), 1);
}
#[test]
fn changed_file_needs_a_new_preview() {
    let d = tempfile::tempdir().unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    lib.add_root(Path::new("/a"), None).unwrap();
    let key = lib.upsert(&[entry("p.jpg", 1)]).unwrap()[0];
    lib.put_preview(key, b"old").unwrap();
    lib.put_cover(key, b"old cover").unwrap();
    assert!(lib.needs_preview(9).unwrap().is_empty());
    let mut edited = entry("p.jpg", 1);
    edited.size = 2;
    assert_eq!(lib.upsert(&[edited]).unwrap(), [key]);
    assert_eq!((lib.preview(key).unwrap(), lib.cover(key).unwrap()), (None, None));
    assert_eq!(lib.needs_preview(9).unwrap().len(), 1);
}

mod raw_file;

#[test]
fn raw_preview_is_turned() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("IMG_7.CR2");
    std::fs::write(&p, raw_file::raw(false, 8, &[raw_file::Part::Strip(6, raw_file::jpeg_bytes(&picture(1200, 800)))])).unwrap();
    assert_eq!(size_of(&make_small(&p).unwrap()), (256, 384));
    std::fs::write(&p, raw_file::raw(false, 1, &[raw_file::Part::Strip(6, raw_file::lossless())])).unwrap();
    assert!(matches!(make_small(&p), Err(PreviewError::Unsupported)));
}
#[test]
fn failed_raw_files_are_tried_again() {
    let d = tempfile::tempdir().unwrap();
    let mut lib = Library::create(&d.path().join("lib.db"), "pass word").unwrap();
    let root = lib.add_root(d.path(), None).unwrap();
    let files: Vec<Entry> = ["a.CR2", "b.nef", "c.jpg", "d.cr2"].iter().map(|n| Entry {
        root, rel: n.to_string(), kind: Kind::Photo, size: 1, modified: 0, taken_at: 0,
        date_source: DateSource::File, cloud_only: false, text: String::new(),
    }).collect();
    let keys = lib.upsert(&files).unwrap();
    for k in &keys[..3] { lib.set_state(*k, State::Failed).unwrap(); }
    assert_eq!(lib.retry_kinds(&["cr2", "nef", "arw", "dng"]).unwrap(), 2);
    let states: Vec<State> = keys.iter().map(|k| lib.get(*k).unwrap().unwrap().state).collect();
    assert_eq!(states, [State::Ok, State::Ok, State::Failed, State::Ok]);
}
/// Checks real camera files in the folder MF_RAW_FOLDER. Prints only counts, never names.
#[test]
#[ignore = "needs a folder of camera files"]
fn real_raw_files_open() {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| ["cr2", "nef", "arw", "dng"].iter().any(|r| x.eq_ignore_ascii_case(r))) { out.push(p) }
        }
    }
    let mut files = Vec::new();
    walk(Path::new(&std::env::var("MF_RAW_FOLDER").unwrap()), &mut files);
    files.sort();
    let sample: Vec<_> = files.iter().step_by((files.len() / 60).max(1)).collect();
    let start = std::time::Instant::now();
    let (mut ok, mut dated, mut tall, mut smallest) = (0, 0, 0, u32::MAX);
    for p in &sample {
        dated += usize::from(mf_core::dates::date_inside(p).is_some());
        if let Ok(jpeg) = make_cover(p) {
            let (w, h) = size_of(&jpeg);
            (ok, tall, smallest) = (ok + 1, tall + usize::from(h > w), smallest.min(w.max(h)));
        }
    }
    println!("raw files {}, tried {}, opened {ok}, dated {dated}, upright {tall}, smallest long side {smallest}, {:?} each", files.len(), sample.len(), start.elapsed() / sample.len().max(1) as u32);
}
