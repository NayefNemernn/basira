//! Previews for the screen: read from the encrypted library on low-priority threads, cropped
//! and shrunk once to the exact size they are drawn at, so drawing never scales a picture.

use mf_core::library::Library;
use slint::{Image, Rgb8Pixel, SharedPixelBuffer};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Condvar, Mutex};

/// Previews held in memory. A full screen shows about 50.
pub const KEEP: usize = 100;
/// Waiting requests beyond this are dropped, oldest first: they have scrolled away.
const WAITING: usize = 60;

type Pixels = SharedPixelBuffer<Rgb8Pixel>;
/// A picture ready to draw, and the size of the whole picture it was cut from.
type Fitted = (Pixels, (f32, f32));

/// A file's preview at the size in screen pixels it is drawn at.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Want {
    key: i64,
    w: u32,
    h: u32,
    cover: bool,
    cut: Cut,
}

/// Which part of the picture is drawn. Places are in thousandths of the picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Cut {
    /// Cropped to fill w × h around a point: the middle, or a face.
    Around(u16, u16),
    /// The whole picture inside w × h.
    Whole,
    /// Only a face and a little around it.
    Face([u16; 4]),
    /// A person's portrait. `key` is the person; the number changes with the portrait.
    Person(i64),
}

const MIDDLE: Cut = Cut::Around(500, 500);

/// A face with a little around it, in the shape of `w` by `h`, at exactly that size.
pub fn around_face(img: &image::RgbImage, place: [f32; 4], w: u32, h: u32) -> image::RgbImage {
    let (pw, ph) = (img.width().max(1) as f32, img.height().max(1) as f32);
    let shape = w as f32 / h.max(1) as f32;
    let high = (place[3] * ph).max(place[2] * pw / shape) * 1.7;
    let high = high.min(ph).min(pw / shape).max(1.0);
    let wide = high * shape;
    let x = ((place[0] + place[2] / 2.0) * pw - wide / 2.0).clamp(0.0, (pw - wide).max(0.0)) as u32;
    let y = ((place[1] + place[3] / 2.0) * ph - high / 2.0).clamp(0.0, (ph - high).max(0.0)) as u32;
    let crop = image::imageops::crop_imm(img, x, y, (wide as u32).max(1), (high as u32).max(1)).to_image();
    image::imageops::resize(&crop, w.max(1), h.max(1), image::imageops::FilterType::Triangle)
}

fn face_only(jpeg: &[u8], place: [f32; 4], w: u32, h: u32) -> Option<Fitted> {
    let img = image::load_from_memory(jpeg).ok()?.into_rgb8();
    let cut = around_face(&img, place, w, h);
    Some((Pixels::clone_from_slice(cut.as_raw(), w, h), (img.width() as f32, img.height() as f32)))
}

fn thousandth(share: f32) -> u16 {
    (share * 1000.0).clamp(0.0, 1000.0) as u16
}

/// Reads and cuts one picture. `None` if there is none yet.
fn make(lib: &Library, want: &Want) -> Option<Fitted> {
    if let Cut::Person(_) = want.cut {
        if let Some(picture) = lib.person_picture(want.key).ok()? {
            return fit(&picture, want.w, want.h, (500, 500));
        }
        // No portrait yet: the best face there is, from its small preview.
        let face = lib.best_face(want.key).ok()??;
        return face_only(&lib.preview(face.file).ok()??, face.place, want.w, want.h);
    }
    let cover = if want.cover { lib.cover(want.key).ok().flatten() } else { None };
    // For the photo screen, the original read at screen size beats a small preview.
    let original = || {
        let file = lib.get(want.key).ok()??;
        mf_core::previews::make_cover(&lib.full_path(&file).ok()?).ok()
    };
    let large = matches!(want.cut, Cut::Whole | Cut::Face(_)) && want.cover;
    let original = if large && cover.is_none() { original() } else { None };
    let bytes = cover.or(original).or_else(|| lib.preview(want.key).ok().flatten())?;
    match want.cut {
        Cut::Whole => inside(&bytes, want.w, want.h),
        Cut::Face(p) => face_only(&bytes, p.map(|n| n as f32 / 1000.0), want.w, want.h),
        Cut::Around(x, y) => fit(&bytes, want.w, want.h, (x, y)),
        Cut::Person(_) => None,
    }
}

type Queue = Arc<(Mutex<Vec<Want>>, Condvar)>;

static READERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// Reader threads running right now, in every cache. Each holds an open, unlocked library.
pub fn reader_threads() -> usize {
    READERS.load(std::sync::atomic::Ordering::SeqCst)
}

/// Counts a reader thread for as long as it lives.
struct Counted;
impl Counted {
    fn new() -> Counted {
        READERS.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Counted
    }
}
impl Drop for Counted {
    fn drop(&mut self) {
        READERS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
    }
}

pub struct PreviewCache {
    ready: HashMap<Want, (Image, u64, (f32, f32))>,
    asked: HashSet<Want>,
    missing: HashSet<Want>,
    queue: Queue,
    done: mpsc::Receiver<(Want, Option<Fitted>)>,
    tick: u64,
    stop: Arc<std::sync::atomic::AtomicBool>,
    threads: Vec<std::thread::JoinHandle<()>>,
}

impl Drop for PreviewCache {
    /// Ends the reader threads, so no open library stays behind after Lock.
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        {
            let _q = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
            self.queue.1.notify_all();
        }
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// Crops a picture to the shape of the tile, around one point as far as the edges allow, and
/// shrinks it to exactly `w` by `h`.
fn fit(jpeg: &[u8], w: u32, h: u32, around: (u16, u16)) -> Option<Fitted> {
    let img = image::load_from_memory(jpeg).ok()?.into_rgb8();
    let (iw, ih) = img.dimensions();
    let (cw, ch) = if iw as u64 * h as u64 > ih as u64 * w as u64 {
        ((ih as u64 * w as u64 / h as u64) as u32, ih)
    } else {
        (iw, (iw as u64 * h as u64 / w as u64) as u32)
    };
    let (cw, ch) = (cw.clamp(1, iw), ch.clamp(1, ih));
    let start = |all: u32, part: u32, at: u16| {
        (all as f32 * at as f32 / 1000.0 - part as f32 / 2.0).clamp(0.0, (all - part) as f32) as u32
    };
    let crop = image::imageops::crop_imm(&img, start(iw, cw, around.0), start(ih, ch, around.1), cw, ch).to_image();
    let img = image::imageops::resize(&crop, w, h, image::imageops::FilterType::Triangle);
    Some((Pixels::clone_from_slice(img.as_raw(), img.width(), img.height()), (iw as f32, ih as f32)))
}

/// Shrinks or enlarges a picture to fit inside `w` by `h`, keeping its shape.
fn inside(jpeg: &[u8], w: u32, h: u32) -> Option<Fitted> {
    let img = image::load_from_memory(jpeg).ok()?.into_rgb8();
    let (iw, ih) = (img.width().max(1) as f64, img.height().max(1) as f64);
    let scale = (w as f64 / iw).min(h as f64 / ih);
    let (nw, nh) = (((iw * scale).round() as u32).max(1), ((ih * scale).round() as u32).max(1));
    let img = image::imageops::resize(&img, nw, nh, image::imageops::FilterType::Triangle);
    Some((Pixels::clone_from_slice(img.as_raw(), img.width(), img.height()), (iw as f32, ih as f32)))
}

impl PreviewCache {
    /// Starts `threads` reader threads, each with its own connection to the library.
    pub fn new(lib_path: PathBuf, password: String, threads: usize) -> PreviewCache {
        let queue: Queue = Arc::new((Mutex::new(Vec::new()), Condvar::new()));
        let (send, done) = mpsc::channel();
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut handles = Vec::new();
        for _ in 0..threads.max(1) {
            let (queue, send, lib_path, password) = (queue.clone(), send.clone(), lib_path.clone(), password.clone());
            let stop = stop.clone();
            handles.push(std::thread::spawn(move || {
                let _alive = Counted::new();
                mf_core::background::lower_this_thread();
                let lib = Library::open(&lib_path, &password).ok();
                loop {
                    let want = {
                        let mut q = queue.0.lock().unwrap_or_else(|e| e.into_inner());
                        loop {
                            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                                return;
                            }
                            match q.pop() {
                                Some(w) => break w,
                                None => q = queue.1.wait(q).unwrap_or_else(|e| e.into_inner()),
                            }
                        }
                    };
                    let pixels = lib.as_ref().and_then(|lib| make(lib, &want));
                    // The window has closed: stop.
                    if send.send((want, pixels)).is_err() {
                        return;
                    }
                }
            }));
        }
        PreviewCache {
            ready: HashMap::new(),
            asked: HashSet::new(),
            missing: HashSet::new(),
            queue,
            done,
            tick: 0,
            stop,
            threads: handles,
        }
    }

    /// The small preview at this size in screen pixels if it is ready. Otherwise asks for it.
    pub fn get(&mut self, key: i64, w: u32, h: u32) -> Option<Image> {
        self.get_shaped(key, w, h, None).map(|p| p.0)
    }

    /// Like `get`, cropped around a face at this place (shares of the picture), and with the size
    /// of the whole picture, to know what was cropped away.
    pub fn get_shaped(&mut self, key: i64, w: u32, h: u32, face: Option<[f32; 4]>) -> Option<(Image, (f32, f32))> {
        let cut = face.map_or(MIDDLE, |[x, y, w, h]| Cut::Around(thousandth(x + w / 2.0), thousandth(y + h / 2.0)));
        self.fetch(Want { key, w: w.clamp(1, 4000), h: h.clamp(1, 4000), cover: false, cut })
    }

    /// The whole picture inside this size: the cover, else the original, else the small preview.
    pub fn get_whole(&mut self, key: i64, w: u32, h: u32) -> Option<Image> {
        self.fetch(Want { key, w: w.clamp(1, 8000), h: h.clamp(1, 8000), cover: true, cut: Cut::Whole }).map(|p| p.0)
    }

    /// Like `get`, from the large cover when there is one.
    pub fn get_cover(&mut self, key: i64, w: u32, h: u32) -> Option<Image> {
        self.fetch(Want { key, w: w.clamp(1, 4000), h: h.clamp(1, 4000), cover: true, cut: MIDDLE }).map(|p| p.0)
    }

    /// Only the face at this place. `large` reads the original, for a face that must be judged.
    pub fn get_face(&mut self, key: i64, place: [f32; 4], w: u32, h: u32, large: bool) -> Option<Image> {
        let cut = Cut::Face(place.map(thousandth));
        self.fetch(Want { key, w: w.clamp(1, 2000), h: h.clamp(1, 2000), cover: large, cut }).map(|p| p.0)
    }

    /// A person's portrait. `version` is their cover face, so a new portrait is drawn at once.
    pub fn get_person(&mut self, person: i64, version: i64, w: u32, h: u32) -> Option<Image> {
        self.fetch(Want { key: person, w: w.clamp(1, 2000), h: h.clamp(1, 2000), cover: false, cut: Cut::Person(version) }).map(|p| p.0)
    }

    fn fetch(&mut self, want: Want) -> Option<(Image, (f32, f32))> {
        if let Some((img, used, shape)) = self.ready.get_mut(&want) {
            *used = self.tick;
            return Some((img.clone(), *shape));
        }
        if self.missing.contains(&want) || !self.asked.insert(want) {
            return None;
        }
        let mut q = self.queue.0.lock().unwrap_or_else(|e| e.into_inner());
        q.push(want);
        if q.len() > WAITING {
            let old = q.remove(0);
            self.asked.remove(&old);
        }
        self.queue.1.notify_one();
        None
    }

    /// Takes in finished previews and keeps at most `KEEP`. Returns true if any arrived.
    pub fn collect(&mut self) -> bool {
        self.tick += 1;
        let mut any = false;
        while let Ok((want, pixels)) = self.done.try_recv() {
            self.asked.remove(&want);
            match pixels {
                Some((p, shape)) => {
                    self.ready.insert(want, (Image::from_rgb8(p), self.tick, shape));
                    any = true;
                }
                None => {
                    self.missing.insert(want);
                }
            }
        }
        while self.ready.len() > KEEP {
            let Some(old) = self.ready.iter().min_by_key(|(_, (_, used, _))| *used).map(|(w, _)| *w) else { break };
            self.ready.remove(&old);
        }
        any
    }

    /// Previews that were not made yet may exist now: ask for them again.
    pub fn retry_missing(&mut self) {
        self.missing.clear();
    }

    /// Lets go of every picture of a face or a person.
    pub fn forget_faces(&mut self) {
        let plain = |w: &Want| !matches!(w.cut, Cut::Face(_) | Cut::Person(_));
        self.ready.retain(|w, _| plain(w));
        self.missing.retain(plain);
    }

    pub fn len(&self) -> usize {
        self.ready.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ready.is_empty()
    }
}
