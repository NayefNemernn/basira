//! Made-up files, faces and pictures. The same every time, so results can be compared.

use image::{codecs::jpeg::JpegEncoder, RgbImage};
use mf_core::faces::{FaceIndex, DIM};
use mf_core::library::{DateSource, Entry, Kind};
use std::path::Path;

const START: i64 = 1_199_145_600; // 1 January 2008
const END: i64 = 1_798_761_600; // 1 January 2027

/// A small, fast, repeatable random number generator (splitmix64).
pub struct Rng(u64);

impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    pub fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// -1.0 to 1.0
    pub fn signed(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    }
}

const EVENTS: [&str; 8] = [
    "Field training exercise", "Vehicle inspection", "First aid course", "تخريج الضباط",
    "Mountain navigation", "National Day parade", "تمرين ميداني", "Hangar opening",
];
const ARABIC: [&str; 4] = ["شهادة تدريب", "صورة جماعية", "تفتيش الآليات", "حفل التخرج"];
const INSIDE: [&str; 6] = [
    "Certificate of completion", "شهادة حضور دورة الإسعافات الأولية", "Building 3 main gate",
    "Vehicle maintenance record", "برنامج الاحتفال", "Safety instructions",
];

pub fn files(n: usize) -> impl Iterator<Item = Entry> {
    let mut r = Rng::new(1);
    (0..n).map(move |i| {
        let (kind, ext) = match r.below(20) {
            0..=15 => (Kind::Photo, "JPG"),
            16..=17 => (Kind::Video, "MP4"),
            18 => (Kind::Document, "pdf"),
            _ => (Kind::Other, "zip"),
        };
        let name = if r.below(5) == 0 {
            format!("{} {i}.{ext}", ARABIC[r.below(4) as usize])
        } else {
            format!("IMG_{i:06}.{ext}")
        };
        let text = if r.below(5) == 0 {
            format!("{} {}", INSIDE[r.below(6) as usize], r.below(100_000))
        } else {
            String::new()
        };
        let taken_at = START + r.below((END - START) as u64) as i64;
        let year = 1970 + taken_at / 31_556_952;
        Entry {
            root: 1,
            rel: format!("Archive/{year}/{}/{name}", EVENTS[r.below(8) as usize]),
            kind,
            size: 200_000 + r.below(12_000_000),
            modified: taken_at,
            taken_at,
            date_source: DateSource::Inside,
            cloud_only: false,
            text,
        }
    })
}

/// Faces per made-up person, about as many as one person has in a large collection.
const PER_PERSON: usize = 50;

fn person(p: usize) -> [f32; DIM] {
    let mut r = Rng::new(1_000_000 + p as u64);
    std::array::from_fn(|_| r.signed())
}

/// A new photo of one of the people in `faces(n)`: their face plus noise, like a real face.
pub fn face_of_someone(n: usize, r: &mut Rng) -> [f32; DIM] {
    let centre = person(r.below((n / PER_PERSON).max(1) as u64) as usize);
    centre.map(|c| c + 0.6 * r.signed())
}

/// A face of someone among `n / 50` made-up people, as the helper would report it.
pub fn found_face(r: &mut Rng, n: usize) -> mf_core::helper::FoundFace {
    let face = mf_core::engine::Face { x: 0.4, y: 0.3, w: 0.1, h: 0.13, points: [[0.0; 2]; 5], score: 0.9 };
    let print = mf_core::faces::pack(&face_of_someone(n, r)).expect("not empty");
    mf_core::helper::FoundFace { face, print }
}

/// A photo of made-up person `p`.
pub fn face_of(p: usize, r: &mut Rng) -> mf_core::helper::FoundFace {
    let face = mf_core::engine::Face { x: 0.4, y: 0.3, w: 0.1, h: 0.13, points: [[0.0; 2]; 5], score: 0.9 };
    let print = mf_core::faces::pack(&person(p).map(|c| c + 0.6 * r.signed())).expect("not empty");
    mf_core::helper::FoundFace { face, print }
}

/// `n` faces of `n / 50` made-up people.
pub fn faces(n: usize) -> FaceIndex {
    let mut r = Rng::new(2);
    let mut index = FaceIndex::with_capacity(n);
    for i in 0..n {
        let centre = person(i / PER_PERSON);
        index.push(&centre.map(|c| c + 0.6 * r.signed()));
    }
    index
}

/// Hills under a grey sky with fine grain, so files are about as large as real photos.
fn picture(w: u32, h: u32, r: &mut Rng) -> RgbImage {
    let (p1, p2, level) = (r.signed() * 3.0, r.signed() * 3.0, 0.45 + r.signed() * 0.12);
    let tone = [110.0 + r.signed() * 30.0, 112.0 + r.signed() * 20.0, 98.0 + r.signed() * 30.0];
    RgbImage::from_fn(w, h, |x, y| {
        let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
        let far = level + 0.08 * (u * 7.0 + p1).sin() + 0.03 * (u * 23.0 + p2).sin();
        let near = level + 0.28 + 0.05 * (u * 11.0 + p2).sin();
        let light = if v < far { 1.0 - v * 0.5 } else if v < near { 0.5 } else { 0.2 };
        let grain = r.signed() * 5.0;
        image::Rgb(tone.map(|t| (t * light + grain).clamp(0.0, 255.0) as u8))
    })
}

pub fn save_jpeg(path: &Path, w: u32, h: u32, r: &mut Rng) -> image::ImageResult<()> {
    let mut bytes = Vec::new();
    JpegEncoder::new_with_quality(&mut bytes, 80).encode_image(&picture(w, h, r))?;
    std::fs::write(path, bytes)?;
    Ok(())
}

/// Writes `count` small previews and `covers` large ones.
pub fn previews(dir: &Path, count: usize, covers: usize) -> image::ImageResult<()> {
    let mut r = Rng::new(3);
    for i in 0..count {
        save_jpeg(&dir.join(format!("p{i:04}.jpg")), 320, 180, &mut r)?;
    }
    for i in 0..covers {
        save_jpeg(&dir.join(format!("cover{i}.jpg")), 1920, 1080, &mut r)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn has_arabic(s: &str) -> bool { s.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)) }

    #[test]
    fn fake_files_repeat() {
        assert!(files(1_000).map(|f| f.rel).eq(files(1_000).map(|f| f.rel)));
        assert!(files(1_000).filter(|f| has_arabic(&f.rel)).count() >= 150);
        assert!(files(1_000).filter(|f| !f.text.is_empty()).count() >= 150);
    }
    #[test]
    fn fake_dates_are_in_range() {
        // 1 January 2008 to 1 January 2027
        assert!(files(5_000).all(|f| (1_199_145_600..1_798_761_600).contains(&f.taken_at)));
    }
    #[test]
    fn previews_are_small_and_varied() {
        let d = tempfile::tempdir().unwrap();
        previews(d.path(), 20, 1).unwrap();
        let size = |n: &str| std::fs::metadata(d.path().join(n)).unwrap().len();
        assert!((4_000..40_000).contains(&size("p0003.jpg")), "{}", size("p0003.jpg"));
        assert_ne!(std::fs::read(d.path().join("p0001.jpg")).unwrap(), std::fs::read(d.path().join("p0002.jpg")).unwrap());
        assert_eq!(image::image_dimensions(d.path().join("cover0.jpg")).unwrap().0, 1920);
    }
}

/// Puts an EXIF block with the date the photo was taken right after a JPEG's start marker.
fn with_date(jpeg: &[u8], taken_at: i64) -> Vec<u8> {
    let (y, m, d) = mf_core::dates::civil(taken_at);
    let s = taken_at.rem_euclid(86_400);
    let date = format!("{y:04}:{m:02}:{d:02} {:02}:{:02}:{:02}\0", s / 3600, s / 60 % 60, s % 60);
    let entry = |tag: u16, kind: u16, count: u32, value: u32| {
        [tag.to_be_bytes().to_vec(), kind.to_be_bytes().to_vec(), count.to_be_bytes().to_vec(), value.to_be_bytes().to_vec()].concat()
    };
    let mut tiff: Vec<u8> = b"MM\0\x2a\0\0\0\x08".to_vec();
    tiff.extend(1u16.to_be_bytes());
    tiff.extend(entry(0x8769, 4, 1, 26));
    tiff.extend(0u32.to_be_bytes());
    tiff.extend(1u16.to_be_bytes());
    tiff.extend(entry(0x9003, 2, 20, 26 + 2 + 12 + 4));
    tiff.extend(0u32.to_be_bytes());
    tiff.extend(date.as_bytes());
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(tiff);
    let mut out = jpeg[..2].to_vec();
    out.extend([0xFF, 0xE1]);
    out.extend(((app1.len() + 2) as u16).to_be_bytes());
    out.extend(app1);
    out.extend(&jpeg[2..]);
    out
}

/// A folder like a unit's archive: `n` photos with dates inside, in event folders by year,
/// a camera folder, some copies left on a desktop folder, and a few videos and documents.
pub fn prepare_folder(dir: &Path, n: usize) -> std::io::Result<()> {
    let mut r = Rng::new(7);
    let day = 86_400i64;
    let events: Vec<(String, i64)> = (0..24)
        .map(|i| {
            let start = START + r.below((END - START) as u64) as i64;
            let year = mf_core::dates::civil(start).0;
            (format!("{year}/{}", EVENTS[i % EVENTS.len()]), start)
        })
        .collect();
    for i in 0..n {
        let (folder, start) = match i % 10 {
            8 => ("DCIM/100CANON".to_string(), START + r.below((END - START) as u64) as i64),
            9 => ("Desktop copies".to_string(), START + r.below((END - START) as u64) as i64),
            _ => events[r.below(events.len() as u64) as usize].clone(),
        };
        let taken = start + r.below(2 * day as u64) as i64;
        let path = dir.join(&folder).join(format!("IMG_{:04}.JPG", i));
        std::fs::create_dir_all(path.parent().unwrap_or(dir))?;
        let mut bytes = Vec::new();
        JpegEncoder::new_with_quality(&mut bytes, 82)
            .encode_image(&picture(1200, 800, &mut r))
            .map_err(std::io::Error::other)?;
        std::fs::write(&path, with_date(&bytes, taken))?;
    }
    for (i, (folder, _)) in events.iter().enumerate().take(6) {
        let p = dir.join(folder);
        std::fs::write(p.join(format!("clip_{i}.mp4")), b"not a real video")?;
        std::fs::write(p.join("Programme.pdf"), b"%PDF-1.4\n%%EOF\n")?;
    }
    Ok(())
}
