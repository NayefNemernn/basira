//! The search by photo page. The face desk does the work; this only shows its answers.

use crate::library_view::{plural, update, View, END, ROW};
use crate::{App, FaceMark, HeadItem, RowItem, Words};
use mf_app::face_desk::{FaceAnswer, FaceAsk, FaceDesk, PhotoResult};
use mf_app::faces_view::{corners, split, MatchRow};
use mf_core::grouping::Levels;
use mf_core::worker::{Progress, Step};
use slint::{ComponentHandle, Image, ModelRc, Rgb8Pixel, SharedPixelBuffer, VecModel};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Where the rows begin, under the page's own header. The same as in faces.slint.
const TOP: f64 = 168.0;
const HEAD: f64 = 52.0;
/// The slider's strict end. Few photos of one person are more alike than this.
const STRICTEST: f32 = 0.75;
/// The searched photo is asked for again after this long while the known faces are being read.
const RETRY: Duration = Duration::from_millis(500);
/// During a scan, new matches are looked for this often.
const REFRESH: Duration = Duration::from_secs(5);

type Pixels = SharedPixelBuffer<Rgb8Pixel>;

/// What the page says instead of results.
#[derive(Clone, PartialEq)]
enum Say {
    Nothing,
    Looking,
    GettingReady,
    NoFace,
    CannotOpen,
    Other(String),
}

/// One search by photo, from choosing the photo until the page is left. Nothing of it is saved.
struct PhotoSearch {
    path: PathBuf,
    /// The number of the question whose answers belong here.
    asked: u64,
    waiting: bool,
    retry: Option<Instant>,
    decoding: Option<Receiver<Option<Pixels>>>,
    picture: Option<Pixels>,
    /// The face looked for, cut out once at the size it is drawn at.
    face: Option<((u32, u32), Image)>,
    /// The faces to choose from, and the one looked for.
    places: Vec<[f32; 4]>,
    chosen: Option<usize>,
    result: Option<PhotoResult>,
    strong: Vec<MatchRow>,
    possible: Vec<MatchRow>,
    scroll: f64,
    say: Say,
    refreshed: Instant,
    /// Faces known when the results were made.
    found_at: u64,
}

pub struct Faces {
    desk: FaceDesk,
    levels: Levels,
    search: Option<PhotoSearch>,
    scanning: bool,
    found: u64,
    /// The share of photos looked at for faces, 0 to 1.
    checked: f32,
    rows: Rc<VecModel<RowItem>>,
    heads: Rc<VecModel<HeadItem>>,
    marks: Rc<VecModel<FaceMark>>,
}

impl Faces {
    pub fn new(ui: &App, desk: FaceDesk, levels: Levels) -> Faces {
        let (rows, heads, marks) = (Rc::new(VecModel::default()), Rc::new(VecModel::default()), Rc::new(VecModel::default()));
        ui.set_faces_rows(ModelRc::from(rows.clone()));
        ui.set_faces_heads(ModelRc::from(heads.clone()));
        ui.set_faces_marks(ModelRc::from(marks.clone()));
        Faces { desk, levels, search: None, scanning: false, found: 0, checked: 1.0, rows, heads, marks }
    }

    /// Waits for corrections to be saved, before the program ends.
    pub fn settle(&self) {
        self.desk.settle(Duration::from_secs(5));
    }

    pub fn is_open(&self) -> bool {
        self.search.is_some()
    }

    /// Still working on an answer. For the development script.
    pub fn busy(&self) -> bool {
        self.search.as_ref().is_some_and(|s| s.waiting || s.retry.is_some() || s.decoding.is_some())
    }

    pub fn scroll(&self) -> f64 {
        self.search.as_ref().map_or(0.0, |s| s.scroll)
    }

    pub fn scrolled(&mut self, by: f64, view_h: f64) {
        if let Some(s) = &mut self.search {
            let most = (height(&s.strong) + height(&s.possible) + TOP + END - view_h).max(0.0);
            s.scroll = (s.scroll + by).clamp(0.0, most);
        }
    }

    pub fn row(&self, i: usize) -> Option<MatchRow> {
        let s = self.search.as_ref()?;
        s.strong.iter().chain(&s.possible).nth(i).cloned()
    }

    fn start(&mut self, path: PathBuf) {
        let asked = self.desk.ask(FaceAsk::Photo(path.clone()));
        self.search = Some(PhotoSearch {
            path,
            asked,
            waiting: true,
            retry: None,
            decoding: None,
            picture: None,
            face: None,
            places: Vec::new(),
            chosen: None,
            result: None,
            strong: Vec::new(),
            possible: Vec::new(),
            scroll: 0.0,
            say: Say::Looking,
            refreshed: Instant::now(),
            found_at: self.found,
        });
    }

    fn pick(&mut self, i: usize) {
        if let Some(s) = self.search.as_mut().filter(|s| i < s.places.len()) {
            s.chosen = Some(i);
            s.face = None;
            s.asked = self.desk.ask(FaceAsk::Look(i));
            s.waiting = true;
            s.say = Say::Looking;
        }
    }

    /// The lowest score shown, from where the slider is.
    fn cut(&self, slider: f32) -> f32 {
        STRICTEST + (self.levels.possible - STRICTEST) * slider.clamp(0.0, 1.0)
    }

    fn sort(&mut self, slider: f32) {
        let (strong, cut) = (self.levels.strong, self.cut(slider));
        if let Some(s) = &mut self.search {
            if let Some(r) = &s.result {
                (s.strong, s.possible) = split(r, strong, cut);
            }
        }
    }

    /// Takes in the desk's answers. Returns whether the page changed.
    pub fn tick(&mut self, ui: &App) -> bool {
        // The searched photo is let go of as soon as its page is left.
        if self.search.is_some() && !matches!(ui.get_page().as_str(), "faces" | "group" | "photo") {
            self.search = None;
            ui.set_faces_picture(Image::default());
            ui.set_faces_face(Image::default());
        }
        let mut changed = false;
        let mut sort = false;
        let answers = self.desk.answers();
        let (scanning, found) = (self.scanning, self.found);
        if let Some(s) = &mut self.search {
            for (_, answer) in answers.into_iter().filter(|(n, _)| *n == s.asked) {
                changed = true;
                match answer {
                    FaceAnswer::Picture(jpeg) => {
                        // Read away from the display thread.
                        let (send, get) = channel();
                        std::thread::spawn(move || {
                            let img = image::load_from_memory(&jpeg).ok().map(|i| i.into_rgb8());
                            let _ = send.send(img.map(|i| Pixels::clone_from_slice(i.as_raw(), i.width(), i.height())));
                        });
                        s.decoding = Some(get);
                    }
                    FaceAnswer::Faces(places) => {
                        s.places = places;
                        s.say = Say::Nothing;
                        s.waiting = false;
                    }
                    FaceAnswer::Found(r) => {
                        s.result = Some(r);
                        s.say = Say::Nothing;
                        s.waiting = false;
                        s.refreshed = Instant::now();
                        s.found_at = found;
                        sort = true;
                        crate::measure::results_shown();
                    }
                    FaceAnswer::GettingReady => {
                        s.say = Say::GettingReady;
                        s.waiting = false;
                        s.retry = Some(Instant::now() + RETRY);
                    }
                    FaceAnswer::NoFace => (s.say, s.waiting) = (Say::NoFace, false),
                    FaceAnswer::CannotOpen => (s.say, s.waiting) = (Say::CannotOpen, false),
                    FaceAnswer::Failed(why) => (s.say, s.waiting) = (Say::Other(why), false),
                    _ => {}
                }
            }
            if let Some(done) = s.decoding.as_ref().and_then(|d| d.try_recv().ok()) {
                s.decoding = None;
                s.picture = done;
                changed = true;
            }
            if s.retry.is_some_and(|t| Instant::now() >= t) {
                s.retry = None;
                s.waiting = true;
                s.asked = self.desk.ask(FaceAsk::Photo(s.path.clone()));
            }
            // The scan found more faces: look again quietly, keeping the place on the page. Not
            // before the photo itself has arrived, because it answers to the same question.
            let more = found != s.found_at && (s.refreshed.elapsed() >= REFRESH || !scanning);
            if s.result.is_some() && s.picture.is_some() && !s.waiting && more {
                s.asked = self.desk.ask(FaceAsk::Look(s.chosen.unwrap_or(0)));
                s.waiting = true;
            }
        }
        if sort {
            self.sort(ui.get_faces_slider());
        }
        changed
    }

    /// Returns whether what the page says about the scan changed.
    pub fn progress(&mut self, p: &Progress) -> bool {
        let checked = if p.faces_total == 0 { 1.0 } else { (p.faces_done as f32 / p.faces_total as f32).min(1.0) };
        let scanning = p.step != Step::Idle;
        let changed = (checked * 100.0) as i32 != (self.checked * 100.0) as i32 || scanning != self.scanning;
        (self.checked, self.scanning, self.found) = (checked, scanning, p.faces_found);
        changed
    }
}

/// The height of one group of rows with its heading.
fn height(rows: &[MatchRow]) -> f64 {
    if rows.is_empty() { 0.0 } else { HEAD + rows.len() as f64 * ROW }
}

fn files(rows: &[MatchRow]) -> u64 {
    rows.iter().map(|r| r.files.len() as u64).sum()
}

/// The face with a little around it, 3 wide by 4 high.
fn cut_face(picture: &Pixels, place: [f32; 4], w: u32, h: u32) -> Option<Image> {
    let (pw, ph) = (picture.width(), picture.height());
    if pw == 0 || ph == 0 {
        return None;
    }
    let (cx, cy) = ((place[0] + place[2] / 2.0) * pw as f32, (place[1] + place[3] / 2.0) * ph as f32);
    let high = (place[3] * ph as f32 * 1.7).max(place[2] * pw as f32 * 1.7 * 4.0 / 3.0).min(ph as f32).min(pw as f32 * 4.0 / 3.0);
    let wide = high * 3.0 / 4.0;
    let x = (cx - wide / 2.0).clamp(0.0, (pw as f32 - wide).max(0.0)) as u32;
    let y = (cy - high / 2.0).clamp(0.0, (ph as f32 - high).max(0.0)) as u32;
    let (cw, ch) = ((wide as u32).clamp(1, pw - x), (high as u32).clamp(1, ph - y));
    let pixels = picture.as_slice();
    let crop = image::RgbImage::from_fn(cw, ch, |i, j| {
        let p = pixels[((y + j) * pw + x + i) as usize];
        image::Rgb([p.r, p.g, p.b])
    });
    let small = image::imageops::resize(&crop, w, h, image::imageops::FilterType::Triangle);
    Some(Image::from_rgb8(Pixels::clone_from_slice(small.as_raw(), w, h)))
}

impl View {
    pub fn search_photo(&mut self, ui: &App, path: PathBuf) {
        ui.set_faces_slider(1.0);
        ui.set_faces_choosing(false);
        ui.set_faces_has_face(false);
        self.faces.start(path);
        ui.set_panel("".into());
        ui.set_page("faces".into());
        self.version += 1;
        self.draw(ui);
    }

    pub fn pick_face(&mut self, ui: &App, i: usize) {
        self.faces.pick(i);
        self.version += 1;
        self.draw(ui);
    }

    pub fn faces_slid(&mut self, ui: &App) {
        self.faces.sort(ui.get_faces_slider());
        let h = ui.get_page_height() as f64;
        self.faces.scrolled(0.0, h);
        self.version += 1;
        self.draw(ui);
    }

    pub(crate) fn draw_faces(&mut self, ui: &App, w: f32, h: f32, px: &dyn Fn(f32) -> u32) {
        let words = ui.global::<Words>();
        let f = &mut self.faces;
        let Some(s) = &mut f.search else { return };

        // Several faces: the photo, to choose one.
        let choosing = !s.places.is_empty() && s.chosen.is_none() && s.picture.is_some();
        ui.set_faces_choosing(choosing);
        if choosing {
            let Some(p) = &s.picture else { return };
            ui.set_faces_picture(Image::from_rgb8(p.clone()));
            let (shape, frame) = ((p.width() as f32, p.height() as f32), (w - 72.0, h - 80.0));
            let marks = s.places.iter().enumerate().filter_map(|(i, place)| {
                let [x, y, w, h] = corners(*place, shape, frame, false)?;
                Some(FaceMark { index: i as i32, x, y, w, h })
            });
            update(&f.marks, marks.collect());
            return;
        }

        let place = s.chosen.and_then(|i| s.places.get(i).copied()).or(s.result.as_ref().map(|r| r.place));
        let size = (px(105.0), px(140.0));
        if s.face.as_ref().is_none_or(|f| f.0 != size) {
            let cut = place.zip(s.picture.as_ref()).and_then(|(place, p)| cut_face(p, place, size.0, size.1));
            s.face = cut.map(|img| (size, img));
            ui.set_faces_has_face(s.face.is_some());
            if let Some((_, img)) = &s.face {
                ui.set_faces_face(img.clone());
            }
        }
        let any = s.result.as_ref().is_some_and(|r| !r.files.is_empty());
        let message = match &s.say {
            Say::Looking if s.result.is_none() => words.get_looking().to_string(),
            Say::GettingReady => words.get_getting_ready().to_string(),
            Say::NoFace => words.get_no_face().to_string(),
            Say::CannotOpen => words.get_cannot_open().to_string(),
            Say::Other(why) => why.clone(),
            _ if s.result.is_some() && !any && f.scanning => format!("{} {}", words.get_nobody(), words.get_checking_continues()),
            _ if s.result.is_some() && !any => words.get_nobody().to_string(),
            _ => String::new(),
        };
        ui.set_faces_message(message.into());
        ui.set_faces_has_results(any);
        let shown = files(&s.strong) + files(&s.possible);
        let mut header = if any { plural(shown, "photo", "photos") } else { String::new() };
        if f.checked < 1.0 {
            let share = format!("Checked {:.0}% of your photos for faces", (f.checked * 100.0).floor());
            header = if header.is_empty() { share } else { format!("{header} · {share}") };
        }
        ui.set_faces_header(header.into());
        // Never who the person is, only whom the matches were often put with.
        let person = s.result.as_ref().and_then(|r| r.person.as_ref()).map(|p| match p.name.as_str() {
            "" => "Often matched with a person you have not named yet".to_string(),
            name => format!("Often matched with {name}"),
        });
        ui.set_faces_person_line(person.unwrap_or_default().into());

        let mut heads = Vec::new();
        let mut wanted = Vec::new();
        let mut y = TOP - s.scroll;
        let mut index = 0;
        for (rows, name) in [(&s.strong, words.get_strong_match()), (&s.possible, words.get_possible_match())] {
            if rows.is_empty() {
                continue;
            }
            if y > TOP - HEAD && y < h as f64 {
                heads.push(HeadItem { y: y as f32, text: name, note: plural(files(rows), "photo", "photos").into() });
            }
            y += HEAD;
            for m in rows {
                if y > TOP - ROW && y < h as f64 {
                    wanted.push((index, m.row.clone(), y));
                }
                y += ROW;
                index += 1;
            }
        }
        update(&f.heads, heads);
        let items = wanted.into_iter().map(|(i, row, y)| self.strip(i, &row, y, w, px)).collect();
        update(&self.faces.rows, items);
    }
}
