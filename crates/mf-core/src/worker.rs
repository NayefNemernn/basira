//! The background scan: lists the added folders, reads dates, makes previews, then finds faces,
//! newest first, at the lowest priority so the window never waits for it.

use crate::background::{lower_this_thread, this_thread_is_lowered};
use crate::dates::date_inside;
use crate::drives::volume_id;
use crate::engine::Look;
use crate::face_store::FaceStore;
use crate::grouping::{join_groups, place_faces, place_the_rest, regroup, Levels};
use crate::helper::{preview_fault, Answer, Ask, Fault, Helper, HelperCommand};
use crate::library::{FileRow, Library, Root};
use crate::previews::{make_cover, make_small};
use crate::rows::{library_rows, row_files};
use crate::scan::{content_hash, list, settle_moves};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Files handed out to the preview threads at once.
const BATCH: usize = 16;
/// Photos asked for at once in the faces step. Finding them walks past all that are done.
const FACE_LIST: usize = 512;
/// Files asked for at once in the dates and previews steps, for the same reason.
const LIST: usize = 512;
/// The longest one photo may take in a helper, with starting it.
const PHOTO_LIMIT: Duration = Duration::from_secs(60);
/// Idle helpers end after this long, which frees their memory.
const HELPER_REST: Duration = Duration::from_secs(5);
/// This many photos in a row stopping the helper means it is the helper that is broken.
const BROKEN_AFTER: usize = 5;
/// Files whose dates are read in one go.
const DATE_BATCH: usize = 64;
/// How often, when idle, to look for drives that came, went or moved. A few file details per
/// added folder, so it costs nothing.
const RECHECK: Duration = Duration::from_secs(5);
/// Progress is shown at most this often.
const PUBLISH_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq)]
pub enum Order {
    AddRoot(PathBuf),
    /// Look at every added folder again for new, changed and deleted files.
    Rescan,
    Pause,
    Resume,
    /// Make this folder's previews before any others: the added location's id and the folder
    /// inside it, with `/` between names.
    FolderFirst(i64, String),
    /// Find faces, or stop finding them and keep what is known.
    Faces(bool),
    /// Stop, and delete every face, name and correction.
    DeleteFaces,
    /// People were corrected: place loose faces and make missing pictures.
    People,
    Stop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Idle,
    Listing,
    Dates,
    Previews,
    Faces,
}

#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub step: Step,
    /// Files seen by the listing that is running or ran last.
    pub listed: u64,
    /// Files whose inside date was looked for in this scan.
    pub dated: u64,
    /// Photos that have a preview.
    pub previewed: u64,
    pub total_photos: u64,
    /// Photos that could not be read.
    pub failed: u64,
    /// Previews made, or photos looked at for faces, per second in this step.
    pub per_second: f32,
    /// Photos looked at for faces, all that can be, and the faces found.
    pub faces_done: u64,
    pub faces_total: u64,
    pub faces_found: u64,
    /// Photos the face AI ran on in the latest scan.
    pub faces_looked: u64,
    /// Photos whose faces could not be looked for.
    pub faces_failed: u64,
    /// The user wants faces to be found.
    pub faces_on: bool,
    /// How often all face data was deleted since the start.
    pub faces_deleted: u64,
    /// Why faces cannot be found right now.
    pub faces_fault: Option<String>,
    /// Scans finished since the start.
    pub scans: u64,
    pub paused: bool,
    pub roots: Vec<Root>,
    /// Goes up whenever new results are saved, so the screen knows when to refresh.
    pub changed: u64,
    /// Every worker thread runs at the lowest priority.
    pub low_priority: bool,
    /// The folder being done first, with its photos done and in all.
    pub focus: Option<(String, u64, u64)>,
    /// Set if the library could not be opened.
    pub error: Option<String>,
}

impl Progress {
    /// The share of photos already looked at, 0 to 1, for "Checked 38%". With a folder, the
    /// share for that folder while it is being done first; otherwise for the whole library.
    pub fn checked_share(&self, folder: Option<&str>) -> f32 {
        let (done, all) = match (&self.focus, folder) {
            (Some((f, done, all)), Some(want)) if f == want => (*done, *all),
            _ => (self.previewed + self.failed, self.total_photos),
        };
        if all == 0 {
            1.0
        } else {
            (done as f32 / all as f32).min(1.0)
        }
    }
}

/// What the user wants done about faces.
#[derive(Clone, Copy, PartialEq)]
enum Wish {
    On,
    Off,
    Delete,
}

#[derive(Default)]
struct Control {
    paused: bool,
    stop: bool,
    add: Vec<PathBuf>,
    rescan: bool,
    first: VecDeque<(i64, String)>,
    faces: Option<Wish>,
    people: bool,
}

impl Control {
    /// New work that should start a fresh scan.
    fn has_new_scan(&self) -> bool {
        self.stop || self.rescan || self.faces.is_some() || !self.add.is_empty()
    }
}

struct Shared {
    control: Mutex<Control>,
    wake: Condvar,
    progress: Mutex<Progress>,
    stop_listing: AtomicBool,
    /// Set by every order that starts a new scan, to end long work between two faces.
    interrupt: AtomicBool,
}

impl Shared {
    fn control(&self) -> std::sync::MutexGuard<'_, Control> {
        self.control.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub struct Worker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl Worker {
    /// Starts the background scan with its own connection to the library. It first looks at
    /// the folders already added, then waits for orders.
    pub fn start(lib_path: PathBuf, password: String) -> Worker {
        Worker::start_checking_every(lib_path, password, RECHECK)
    }

    /// As `start`, looking for drives that came, went or moved every `every`.
    pub fn start_checking_every(lib_path: PathBuf, password: String, every: Duration) -> Worker {
        Worker::begin(lib_path, password, every, Arc::default(), None)
    }

    /// As `start`, opening pictures in helper processes and finding faces, which `store` then
    /// holds. Without a helper there are only previews.
    pub fn start_with(lib_path: PathBuf, password: String, store: Arc<FaceStore>, helper: Option<HelperCommand>) -> Worker {
        Worker::begin(lib_path, password, RECHECK, store, helper)
    }

    fn begin(lib_path: PathBuf, password: String, every: Duration, store: Arc<FaceStore>, helper: Option<HelperCommand>) -> Worker {
        let shared = Arc::new(Shared {
            control: Mutex::new(Control { rescan: true, ..Control::default() }),
            wake: Condvar::new(),
            progress: Mutex::new(Progress::default()),
            stop_listing: AtomicBool::new(false),
            interrupt: AtomicBool::new(false),
        });
        let inner = shared.clone();
        let thread = std::thread::Builder::new()
            .name("scan".into())
            .spawn(move || run(&inner, &lib_path, &password, every, store, helper))
            .ok();
        Worker { shared, thread }
    }

    pub fn send(&self, order: Order) {
        let mut c = self.shared.control();
        match order {
            Order::AddRoot(path) => c.add.push(path),
            Order::Rescan => c.rescan = true,
            // A deletion that was asked for happens, whatever is ordered before it is done.
            Order::Faces(_) if c.faces == Some(Wish::Delete) => {}
            Order::Faces(on) => c.faces = Some(if on { Wish::On } else { Wish::Off }),
            Order::DeleteFaces => c.faces = Some(Wish::Delete),
            Order::People => c.people = true,
            Order::Pause => c.paused = true,
            Order::Resume => c.paused = false,
            Order::FolderFirst(root, folder) => {
                c.first.retain(|f| f != &(root, folder.clone()));
                c.first.push_front((root, folder));
            }
            Order::Stop => {
                c.stop = true;
                self.shared.stop_listing.store(true, Ordering::Relaxed);
            }
        }
        if c.has_new_scan() {
            self.shared.interrupt.store(true, Ordering::Relaxed);
        }
        self.shared.wake.notify_all();
    }

    /// A copy of the latest progress. Cheap enough for every frame.
    pub fn progress(&self) -> Progress {
        self.shared.progress.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl Drop for Worker {
    /// Asks the scan to stop and returns at once: the window never waits for a batch of
    /// pictures to finish. The thread ends by itself; its writes are whole transactions, so
    /// one cut short by the program closing leaves the library as it was.
    fn drop(&mut self) {
        self.send(Order::Stop);
        self.thread.take();
    }
}

/// What to make for one photo.
#[derive(Clone, Copy)]
struct Wanted {
    small: bool,
    cover: bool,
}

struct Job {
    key: i64,
    ask: Ask,
    /// The content the photo's known faces were found in, to be compared first.
    content: Option<i64>,
}

struct Made {
    key: i64,
    answer: Answer,
    /// The content hash, when faces were asked for.
    content: Option<i64>,
    /// The content is still the same, so its faces were not looked for again.
    same: bool,
}

/// Does a job in a helper process, or right here when there is none.
struct Hand {
    helper: Option<Helper>,
    /// The helper has answered at least once, so a crash is the photo's doing.
    proven: bool,
}

impl Hand {
    fn here(ask: &Ask) -> Answer {
        let none = || Fault::NoHelper("The part of Basira that finds faces is missing".into());
        Answer {
            small: ask.small.then(|| make_small(&ask.path).map_err(preview_fault)),
            cover: ask.cover.then(|| make_cover(&ask.path).map_err(preview_fault)),
            faces: ask.faces.map(|_| Err(none())),
            portrait: ask.portrait.map(|_| Err(none())),
        }
    }

    fn answer(&mut self, ask: &Ask) -> Answer {
        let Some(helper) = &mut self.helper else { return Hand::here(ask) };
        let mut answer = helper.ask(ask);
        fn fault<T>(r: &Option<Result<T, Fault>>) -> Option<&Fault> {
            r.as_ref().and_then(|r| r.as_ref().err())
        }
        let stopped = |f: Option<&Fault>| matches!(f, Some(Fault::Crashed | Fault::TooSlow | Fault::NoHelper(_)));
        let missing = |f: Option<&Fault>| matches!(f, Some(Fault::NoHelper(_)));
        let (small, cover) = (fault(&answer.small), fault(&answer.cover));
        if missing(small) || missing(cover) || !self.proven && (stopped(small) || stopped(cover)) {
            // A helper that does not work at all must not cost any previews.
            let local = Hand::here(&Ask { faces: None, portrait: None, ..ask.clone() });
            (answer.small, answer.cover) = (local.small, local.cover);
        } else if ![small, cover, fault(&answer.faces), fault(&answer.portrait)].into_iter().any(stopped) {
            self.proven = true;
        }
        answer
    }

    fn run(&mut self, job: Job) -> Made {
        let content = job.ask.faces.and_then(|_| content_hash(&job.ask.path).ok());
        if content.is_some() && content == job.content {
            return Made { key: job.key, answer: Answer::default(), content, same: true };
        }
        Made { key: job.key, answer: self.answer(&job.ask), content, same: false }
    }
}

/// Threads that decode pictures. One on a PC with two cores or fewer, otherwise two.
struct Pool {
    jobs: Option<Sender<Job>>,
    made: Receiver<Made>,
    threads: Vec<JoinHandle<()>>,
    lowered: Arc<AtomicBool>,
}

impl Pool {
    fn new(helper: Option<&HelperCommand>) -> Pool {
        let count = if std::thread::available_parallelism().map_or(1, |n| n.get()) <= 2 { 1 } else { 2 };
        let (jobs, inbox) = channel::<Job>();
        let inbox = Arc::new(Mutex::new(inbox));
        let (done, made) = channel();
        let lowered = Arc::new(AtomicBool::new(true));
        let threads = (0..count)
            .filter_map(|i| {
                let (inbox, done, lowered) = (inbox.clone(), done.clone(), lowered.clone());
                let mut hand = Hand { helper: helper.map(|c| Helper::new(c.clone(), PHOTO_LIMIT)), proven: false };
                std::thread::Builder::new()
                    .name(format!("previews {i}"))
                    .spawn(move || {
                        lower_this_thread();
                        if !this_thread_is_lowered() {
                            lowered.store(false, Ordering::Relaxed);
                        }
                        loop {
                            let job = inbox.lock().unwrap_or_else(|e| e.into_inner()).recv_timeout(HELPER_REST);
                            let job = match job {
                                Ok(job) => job,
                                Err(RecvTimeoutError::Timeout) => {
                                    if let Some(h) = &mut hand.helper {
                                        h.close();
                                    }
                                    continue;
                                }
                                Err(RecvTimeoutError::Disconnected) => break,
                            };
                            if done.send(hand.run(job)).is_err() {
                                break;
                            }
                        }
                    })
                    .ok()
            })
            .collect();
        Pool { jobs: Some(jobs), made, threads, lowered }
    }

    /// Makes everything asked for and returns it once all is done.
    fn run(&self, jobs: Vec<Job>) -> Vec<Made> {
        let n = jobs.len();
        let Some(sender) = &self.jobs else { return Vec::new() };
        for job in jobs {
            if sender.send(job).is_err() {
                return Vec::new();
            }
        }
        (0..n).filter_map(|_| self.made.recv().ok()).collect()
    }
}

impl Drop for Pool {
    fn drop(&mut self) {
        self.jobs = None;
        for t in self.threads.drain(..) {
            let _ = t.join();
        }
    }
}

/// The scan thread's own copy of the progress, shown to the screen at most 4 times a second.
struct Report<'a> {
    shared: &'a Shared,
    now: Progress,
    shown_at: Instant,
    step_started: Option<(Instant, u64)>,
    /// When the photos were last counted, how long that took, and how often it was done.
    counted_at: Instant,
    count_took: Duration,
    counted: u64,
}

/// Counting may take one part in this many of the scan's time.
const COUNT_SHARE: u32 = 20;

impl Report<'_> {
    fn new(shared: &Shared) -> Report<'_> {
        let now = Instant::now();
        Report { shared, now: Progress::default(), shown_at: now, step_started: None, counted_at: now, count_took: Duration::ZERO, counted: 0 }
    }

    /// Counts the photos. This walks the whole library, which takes long when it is very large.
    fn count_photos(&mut self, lib: &Library) {
        let start = Instant::now();
        if let Ok((all, previewed, failed)) = lib.photo_counts() {
            (self.now.total_photos, self.now.previewed, self.now.failed) = (all, previewed, failed);
        }
        (self.counted_at, self.count_took) = (Instant::now(), start.elapsed());
        self.counted += 1;
    }

    fn show(&mut self, lib: &Library, force: bool) {
        if !force && self.shown_at.elapsed() < PUBLISH_EVERY {
            return;
        }
        // The faces step does not change these.
        let due = self.now.step != Step::Faces && self.counted_at.elapsed() >= self.count_took * COUNT_SHARE;
        if force || due {
            self.count_photos(lib);
        }
        self.publish(lib);
    }

    fn publish(&mut self, lib: &Library) {
        if let Ok(roots) = lib.roots() {
            self.now.roots = roots;
        }
        if let Some((since, at_start)) = self.step_started {
            let secs = since.elapsed().as_secs_f32().max(0.001);
            let done = if self.now.step == Step::Faces { self.now.faces_done } else { self.now.previewed };
            self.now.per_second = done.saturating_sub(at_start) as f32 / secs;
        }
        self.now.paused = self.shared.control().paused;
        *self.shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = self.now.clone();
        self.shown_at = Instant::now();
    }

    fn step(&mut self, lib: &Library, step: Step) {
        if step == Step::Idle && self.now.step == Step::Idle && self.counted > 0 {
            // Still waiting: nothing was scanned since the last count.
            return self.publish(lib);
        }
        self.now.step = step;
        self.show(lib, true);
    }

    fn saved(&mut self, lib: &Library) {
        self.now.changed += 1;
        self.show(lib, false);
    }
}

/// Waits while paused. Returns true if new orders mean the scan should start again.
fn hold(shared: &Shared, report: &mut Report, lib: &Library) -> bool {
    let mut c = shared.control();
    if c.paused && !c.has_new_scan() {
        drop(c);
        report.show(lib, true);
        c = shared.control();
        while c.paused && !c.has_new_scan() {
            c = shared.wake.wait(c).unwrap_or_else(|e| e.into_inner());
        }
        drop(c);
        report.show(lib, true);
        c = shared.control();
    }
    c.has_new_scan()
}

/// The strong level the library's unsure faces were grouped with, times 10,000.
const LEVEL: &str = "grouped at level";

/// What the faces step needs.
struct Faces {
    store: Arc<FaceStore>,
    levels: Levels,
    /// The user wants faces and there is a helper to find them.
    on: bool,
    /// Whether the helper has found faces, or their absence, in any photo.
    proven: bool,
    /// Photos that stopped the helper before it was proven.
    suspects: Vec<i64>,
    /// How many faces were confirmed when the levels were last tuned.
    tuned_for: Option<u64>,
}

impl Faces {
    /// Reads the known faces and groups them again if the app's levels changed.
    fn prepare(&mut self, shared: &Shared, lib: &mut Library, report: &mut Report) -> rusqlite::Result<()> {
        lib.start_matcher(crate::faces::MATCHER)?;
        self.levels = lib.levels()?;
        self.store.fill(lib)?;
        self.count(lib, report)?;
        let level = (self.levels.strong * 10_000.0) as i64;
        if lib.fact(LEVEL)?.is_some_and(|l| l != level) && !self.store.is_empty() {
            regroup(lib, &self.store, &self.levels, &shared.interrupt)?;
        }
        // Cut short, the faces left over are placed with the next faces step.
        lib.set_fact(LEVEL, level)
    }

    /// Levels from the people the user confirmed, worked out again only when more are
    /// confirmed. A change groups the unsure faces again.
    fn tune(&mut self, lib: &mut Library, stop: &AtomicBool) -> rusqlite::Result<()> {
        let confirmed = lib.confirmed_count()?;
        if self.tuned_for == Some(confirmed) || lib.printing_any()? {
            return Ok(());
        }
        if let Some(levels) = crate::accuracy::tuned_levels(lib, &self.levels)? {
            lib.set_levels(&levels)?;
            self.levels = levels;
            regroup(lib, &self.store, &self.levels, stop)?;
            lib.set_fact(LEVEL, (levels.strong * 10_000.0) as i64)?;
        }
        if !stop.load(Ordering::Relaxed) {
            self.tuned_for = Some(confirmed);
        }
        Ok(())
    }

    fn count(&self, lib: &Library, report: &mut Report) -> rusqlite::Result<()> {
        let (done, all, found) = lib.face_counts()?;
        let on = lib.faces_on()?;
        // Turned off, nothing is being looked at, but what was found can still be searched.
        (report.now.faces_done, report.now.faces_total) = if on { (done, all) } else { (0, 0) };
        (report.now.faces_on, report.now.faces_found) = (on, found);
        report.now.faces_failed = lib.face_failures()?;
        Ok(())
    }

    /// Asks for the faces of these photos and saves them. Returns false if the helper does not work.
    fn find(&mut self, lib: &mut Library, pool: &Pool, report: &mut Report, files: &[FileRow]) -> rusqlite::Result<bool> {
        let mut jobs = Vec::with_capacity(files.len());
        for f in files {
            if let Ok(path) = lib.full_path(f) {
                // New fingerprints are wanted even if the photo is the same.
                let content = if lib.printing_again(f.key)? { None } else { lib.face_content(f.key)? };
                jobs.push(Job { key: f.key, ask: Ask { path, faces: Some(Look::Twice), ..Ask::default() }, content });
            }
        }
        for m in pool.run(jobs) {
            let Some(found) = m.answer.faces else {
                if m.same {
                    lib.still_the_same(m.key)?;
                    report.now.faces_done += 1;
                }
                continue;
            };
            report.now.faces_looked += 1;
            match found {
                Ok(faces) if lib.printing_again(m.key)? => {
                    // Grouped again once every photo has its new fingerprints.
                    let printed = lib.print_again(m.key, &faces)?;
                    self.store.add(&printed);
                    self.proven = true;
                }
                Ok(faces) => {
                    let ids = lib.put_faces(m.key, m.content, &faces)?;
                    self.store.add(&ids.iter().zip(&faces).map(|(id, f)| (*id, f.print)).collect::<Vec<_>>());
                    place_faces(lib, &self.store, &ids, &self.levels)?;
                    report.now.faces_found += ids.len() as u64;
                    self.proven = true;
                }
                // Gone with its drive: left as it is, to be looked at once the drive is back.
                Err(Fault::Gone) if gone_with_drive(lib, m.key)? => continue,
                Err(Fault::AiMissing(why) | Fault::NoHelper(why)) => {
                    report.now.faces_fault = Some(why);
                    return Ok(false);
                }
                Err(Fault::Crashed | Fault::TooSlow) if !self.proven => {
                    self.suspects.push(m.key);
                    if self.suspects.len() >= BROKEN_AFTER {
                        self.suspects.clear();
                        report.now.faces_fault = Some("The part of Basira that finds faces keeps stopping".into());
                        return Ok(false);
                    }
                    continue;
                }
                Err(fault) => {
                    lib.fail_faces(m.key, &format!("{fault:?}"))?;
                    report.now.faces_failed += 1;
                }
            }
            report.now.faces_done += 1;
        }
        if self.proven {
            for key in self.suspects.drain(..) {
                lib.fail_faces(key, "Crashed")?;
                report.now.faces_failed += 1;
                report.now.faces_done += 1;
            }
        }
        report.now.faces_fault = None;
        Ok(true)
    }

    /// What follows once all faces are found, or after a correction: every face gets a person,
    /// groups of the same person are joined, and people on the People page get a picture.
    fn finish(&mut self, shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report) -> rusqlite::Result<()> {
        let stop = &shared.interrupt;
        if lib.regroup_due()? {
            regroup(lib, &self.store, &self.levels, stop)?;
            if !stop.load(Ordering::Relaxed) {
                lib.regrouped()?;
            }
        }
        self.tune(lib, stop)?;
        place_the_rest(lib, &self.store, &self.levels, stop)?;
        join_groups(lib, &self.store, &self.levels, stop)?;
        report.saved(lib);
        // A portrait that cannot be made is left out until the next scan.
        let mut tried = std::collections::HashSet::new();
        while !stop.load(Ordering::Relaxed) {
            let next: Vec<_> = lib.needs_picture(BATCH + tried.len())?.into_iter().filter(|p| tried.insert(p.0)).take(BATCH).collect();
            if next.is_empty() {
                break;
            }
            let mut jobs = Vec::new();
            for (person, _, file, place) in &next {
                let ask = Ask { path: lib.full_path(file)?, portrait: Some(*place), ..Ask::default() };
                jobs.push(Job { key: *person, ask, content: None });
            }
            for m in pool.run(jobs) {
                let face = next.iter().find(|p| p.0 == m.key).map(|p| p.1);
                if let (Some(Ok(picture)), Some(face)) = (m.answer.portrait, face) {
                    lib.put_picture(m.key, face, &picture)?;
                }
            }
            report.saved(lib);
        }
        if !stop.load(Ordering::Relaxed) {
            self.store.organise_if_needed(lib)?;
        }
        Ok(())
    }
}

fn run(shared: &Shared, lib_path: &std::path::Path, password: &str, every: Duration, store: Arc<FaceStore>, helper: Option<HelperCommand>) {
    lower_this_thread();
    let mut report = Report::new(shared);
    let mut lib = match Library::open(lib_path, password) {
        Ok(lib) => lib,
        Err(e) => {
            report.now.error = Some(e.to_string());
            *shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = report.now.clone();
            return;
        }
    };
    let pool = Pool::new(helper.as_ref());
    let mut faces = Faces { store, levels: Levels::DEFAULT, on: false, proven: false, suspects: Vec::new(), tuned_for: None };
    if faces.prepare(shared, &mut lib, &mut report).is_err() {
        report.now.faces_fault = Some("The saved faces could not be read".into());
    }
    report.now.low_priority = this_thread_is_lowered() && pool.lowered.load(Ordering::Relaxed);
    loop {
        let (adds, wish) = {
            let mut c = shared.control();
            while !c.has_new_scan() {
                drop(c);
                report.step(&lib, Step::Idle);
                c = shared.control();
                if c.has_new_scan() {
                    break;
                }
                if std::mem::take(&mut c.people) {
                    drop(c);
                    if lib.faces_on().unwrap_or(false) {
                        let _ = faces.finish(shared, &mut lib, &pool, &mut report);
                    }
                    c = shared.control();
                    continue;
                }
                c = shared.wake.wait_timeout(c, every).unwrap_or_else(|e| e.into_inner()).0;
                if !c.has_new_scan() && !c.paused {
                    drop(c);
                    let changed = drives_changed(&lib);
                    c = shared.control();
                    c.rescan |= changed;
                }
            }
            if c.stop {
                break;
            }
            c.rescan = false;
            // The scan itself ends with everything a correction needs.
            c.people = false;
            shared.interrupt.store(false, Ordering::Relaxed);
            (std::mem::take(&mut c.add), c.faces.take())
        };
        match wish {
            Some(Wish::On) => {
                let _ = lib.set_faces_on(true);
                faces.suspects.clear();
            }
            Some(Wish::Off) => {
                let _ = lib.set_faces_on(false);
            }
            Some(Wish::Delete) => {
                // Cleared even if deleting fails, and tried again with the next order.
                faces.store.clear();
                match lib.delete_all_faces() {
                    Ok(()) => (report.now.faces_deleted, report.now.faces_fault) = (report.now.faces_deleted + 1, None),
                    Err(e) => report.now.faces_fault = Some(format!("The face data could not be deleted: {e}")),
                }
            }
            None => {}
        }
        faces.on = helper.is_some() && lib.faces_on().unwrap_or(false);
        let _ = faces.count(&lib, &mut report);
        for path in adds {
            let _ = lib.add_root(&path, volume_id(&path));
        }
        if scan(shared, &mut lib, &pool, &mut report, &mut faces).is_err() {
            // A failed write: wait for the next order instead of trying again at once.
            report.step(&lib, Step::Idle);
            let mut c = shared.control();
            while !c.has_new_scan() {
                c = shared.wake.wait(c).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
    report.now.step = Step::Idle;
    report.show(&lib, true);
}

/// One whole scan. Returns early, without error, when new orders mean it should start again.
fn scan(shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report, faces: &mut Faces) -> rusqlite::Result<()> {
    // 1. List every added folder.
    report.now.listed = 0;
    report.now.dated = 0;
    report.now.faces_looked = 0;
    report.step_started = None;
    report.step(lib, Step::Listing);
    let mut gone = Vec::new();
    shared.stop_listing.store(shared.control().stop, Ordering::Relaxed);
    for root in lib.roots()? {
        let base = report.now.listed;
        let done = list(lib, root.id, &shared.stop_listing, &|n| {
            // Listing is shown as it goes; a pause waits here, between groups of files.
            if let Ok(mut p) = shared.progress.lock() {
                p.listed = base + n;
            }
            let mut c = shared.control();
            while c.paused && !c.stop {
                c = shared.wake.wait(c).unwrap_or_else(|e| e.into_inner());
            }
        })?;
        report.now.listed = base + done.seen;
        gone.extend(done.gone);
        report.saved(lib);
        if shared.control().stop {
            return Ok(());
        }
    }
    if shared.control().has_new_scan() {
        return Ok(());
    }
    settle_moves(lib, &gone, &shared.interrupt)?;
    faces.count(lib, report)?;

    // 2. Look inside photos and videos whose only date is the file date.
    report.step(lib, Step::Dates);
    loop {
        if hold(shared, report, lib) {
            return Ok(());
        }
        // Asked for in long lists, because finding them walks past every file that is done.
        let files = lib.needs_date(LIST)?;
        if files.is_empty() {
            break;
        }
        for part in files.chunks(DATE_BATCH) {
            if hold(shared, report, lib) {
                return Ok(());
            }
            report.now.dated += date_batch(lib, part, &shared.stop_listing)?;
            report.saved(lib);
        }
    }

    // 3. Previews: a folder asked for first, then one photo and the cover of every row, then
    //    every other photo, newest first.
    report.step_started = None;
    report.step(lib, Step::Previews);
    report.step_started = Some((Instant::now(), report.now.previewed));
    if row_pass(shared, lib, pool, report, faces, true)? {
        return Ok(());
    }
    loop {
        if folders_first(shared, lib, pool, report, faces)? {
            return Ok(());
        }
        let files = lib.needs_preview(LIST)?;
        if files.is_empty() {
            break;
        }
        for (i, part) in files.chunks(BATCH).enumerate() {
            // A folder asked for, or a new order, goes first, as before.
            if i > 0 && folders_first(shared, lib, pool, report, faces)? {
                return Ok(());
            }
            let jobs = part.iter().filter_map(|f| job(lib, f, Wanted { small: true, cover: false })).collect();
            save(lib, pool.run(jobs))?;
            report.saved(lib);
        }
    }
    // The photo a row shows first can change as previews are made, so make missing covers last.
    if row_pass(shared, lib, pool, report, faces, false)? {
        return Ok(());
    }

    // 4. Faces, in every photo not looked at yet.
    if faces.on {
        faces.count(lib, report)?;
        report.step_started = Some((Instant::now(), report.now.faces_done));
        report.step(lib, Step::Faces);
        'all: loop {
            // Asked for in long lists, because finding them walks past every photo that is done.
            let files = lib.needs_faces(FACE_LIST)?;
            let before = report.now.faces_done;
            for part in files.chunks(BATCH) {
                if folders_first(shared, lib, pool, report, faces)? {
                    return Ok(());
                }
                if !faces.find(lib, pool, report, part)? {
                    break 'all;
                }
                report.saved(lib);
            }
            // Photos that could not be marked, such as those of a drive that went, wait for the next scan.
            if report.now.faces_done == before {
                break;
            }
        }
        faces.finish(shared, lib, pool, report)?;
        if shared.control().has_new_scan() {
            return Ok(());
        }
        faces.count(lib, report)?;
    }
    report.now.focus = None;
    report.now.scans += 1;
    Ok(())
}

/// Goes through every row and makes the cover of the photo it shows first. With `start`,
/// rows that have no preview at all get one for their oldest photo, which they show first.
/// Returns true if the scan should start again.
fn row_pass(shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report, faces: &mut Faces, start: bool) -> rusqlite::Result<bool> {
    let mut offset = 0;
    loop {
        if folders_first(shared, lib, pool, report, faces)? {
            return Ok(true);
        }
        let rows = library_rows(lib, offset, 200)?;
        if rows.is_empty() {
            return Ok(false);
        }
        offset += rows.len();
        let mut jobs = Vec::new();
        for row in rows.iter().filter(|r| r.photos > 0) {
            match row.cover_key {
                Some(key) if lib.cover(key)?.is_none() => {
                    if let Some(j) = lib.get(key)?.and_then(|f| job(lib, &f, Wanted { small: false, cover: true })) {
                        jobs.push(j);
                    }
                }
                None if start => {
                    // Files are newest first, so the oldest are at the end.
                    let all = (row.photos + row.videos + row.documents + row.others) as usize;
                    let oldest = row_files(lib, row, all.saturating_sub(50), 50)?
                        .into_iter()
                        .rev()
                        .find(|f| f.kind == crate::library::Kind::Photo && f.state == crate::library::State::Ok);
                    if let Some(j) = oldest.and_then(|f| job(lib, &f, Wanted { small: true, cover: true })) {
                        jobs.push(j);
                    }
                }
                _ => {}
            }
        }
        while !jobs.is_empty() {
            if folders_first(shared, lib, pool, report, faces)? {
                return Ok(true);
            }
            let part: Vec<Job> = jobs.drain(..jobs.len().min(BATCH)).collect();
            save(lib, pool.run(part))?;
            report.saved(lib);
        }
    }
}

/// Does the folders asked for first. Returns true if the scan should start again.
fn folders_first(shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report, faces: &mut Faces) -> rusqlite::Result<bool> {
    loop {
        if hold(shared, report, lib) {
            return Ok(true);
        }
        let Some((root, folder)) = shared.control().first.front().cloned() else {
            return Ok(false);
        };
        let files = lib.needs_preview_in(root, &folder, BATCH)?;
        if files.is_empty() {
            // Then its faces. The next round looks at new orders before it goes on.
            let left = if faces.on { lib.needs_faces_in(root, &folder, BATCH)? } else { Vec::new() };
            let before = report.now.faces_done;
            if !left.is_empty() && faces.find(lib, pool, report, &left)? && report.now.faces_done > before {
                report.saved(lib);
                continue;
            }
            let mut c = shared.control();
            if c.first.front() == Some(&(root, folder.clone())) {
                c.first.pop_front();
            }
            drop(c);
            if let Some((_, done, all)) = &mut report.now.focus {
                *done = *all;
            }
            continue;
        }
        if report.now.focus.as_ref().map(|f| &f.0) != Some(&folder) {
            let all = lib.needs_preview_in(root, &folder, usize::MAX >> 1)?.len() as u64;
            report.now.focus = Some((folder.clone(), 0, all));
        }
        let jobs = files.iter().filter_map(|f| job(lib, f, Wanted { small: true, cover: false })).collect();
        let made = pool.run(jobs);
        if let Some((_, done, _)) = &mut report.now.focus {
            *done += made.len() as u64;
        }
        save(lib, made)?;
        report.saved(lib);
    }
}

/// Reads the date inside each file and saves what was found. Returns how many were looked at.
/// A file that cannot be found is only taken as gone when its drive is still here. When the
/// drive is away it is marked away and its files are left as they are, to be read once it
/// is back.
fn date_batch(lib: &mut Library, files: &[FileRow], stop: &AtomicBool) -> rusqlite::Result<u64> {
    let mut found = Vec::with_capacity(files.len());
    for f in files {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        let Ok(path) = lib.full_path(f) else { continue };
        match date_inside(&path) {
            Some(t) => found.push((f.key, Some(t))),
            None if path.exists() || !mark_if_away(lib, f.root)? => found.push((f.key, None)),
            None => {}
        }
    }
    lib.finish_dates(&found)?;
    Ok(found.len() as u64)
}

/// Marks a drive away when it is no longer there. Returns whether it is away.
fn mark_if_away(lib: &mut Library, root: i64) -> rusqlite::Result<bool> {
    let Some(info) = lib.roots()?.into_iter().find(|r| r.id == root) else { return Ok(false) };
    if crate::scan::root_here(&info).is_some() {
        return Ok(false);
    }
    lib.set_root_online(root, false, &info.path)?;
    Ok(true)
}

/// Whether a file could not be read because its drive is away (which is then marked away).
fn gone_with_drive(lib: &mut Library, key: i64) -> rusqlite::Result<bool> {
    match lib.get(key)? {
        Some(f) => mark_if_away(lib, f.root),
        None => Ok(false),
    }
}

/// Whether the drives are not as the library last saw them: one came, went or moved.
fn drives_changed(lib: &Library) -> bool {
    lib.roots().is_ok_and(|roots| {
        roots.iter().any(|r| match crate::scan::root_here(r) {
            Some(path) => !r.online || path != r.path,
            None => r.online,
        })
    })
}

fn job(lib: &Library, file: &FileRow, wanted: Wanted) -> Option<Job> {
    let ask = |path| Ask { path, small: wanted.small, cover: wanted.cover, ..Ask::default() };
    lib.full_path(file).ok().map(|path| Job { key: file.key, ask: ask(path), content: None })
}

fn save(lib: &mut Library, made: Vec<Made>) -> rusqlite::Result<()> {
    let (mut small, mut covers, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for m in made {
        match m.answer.small {
            Some(Ok(bytes)) => small.push((m.key, bytes)),
            // Gone with its drive: left as it is, to be made once the drive is back.
            Some(Err(Fault::Gone)) if gone_with_drive(lib, m.key)? => {}
            Some(Err(_)) => failed.push(m.key),
            None => {}
        }
        // A photo whose small preview was made but whose cover was not keeps the preview.
        if let Some(Ok(bytes)) = m.answer.cover {
            covers.push((m.key, bytes));
        }
    }
    lib.put_previews(&small, &covers, &failed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    /// A listed drive with three photos, then pulled out.
    fn pulled() -> (tempfile::TempDir, Library, PathBuf, PathBuf) {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Drive");
        std::fs::create_dir(&root).unwrap();
        for i in 0..3 {
            image::RgbImage::new(8, 8).save(root.join(format!("p{i}.jpg"))).unwrap();
        }
        let mut lib = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
        let id = lib.add_root(&root, volume_id(&root)).unwrap();
        crate::scan::list(&mut lib, id, &AtomicBool::new(false), &|_| {}).unwrap();
        let away = d.path().join("away");
        std::fs::rename(&root, &away).unwrap();
        (d, lib, root, away)
    }
    fn plug_back(lib: &mut Library, root: &PathBuf, away: &PathBuf) {
        std::fs::rename(away, root).unwrap();
        lib.set_root_online(1, true, root).unwrap();
    }

    fn shared() -> Shared {
        Shared {
            control: Mutex::new(Control::default()),
            wake: Condvar::new(),
            progress: Mutex::new(Progress::default()),
            stop_listing: AtomicBool::new(false),
            interrupt: AtomicBool::new(false),
        }
    }

    #[test]
    fn waiting_does_not_count_the_library_again() {
        let (_d, lib, ..) = pulled();
        let shared = shared();
        let mut report = Report::new(&shared);
        report.step(&lib, Step::Previews);
        report.step(&lib, Step::Idle);
        let before = report.counted;
        for _ in 0..5 {
            report.step(&lib, Step::Idle);
        }
        assert_eq!(report.counted, before);
    }

    #[test]
    fn a_slow_count_is_made_less_often() {
        let (_d, lib, ..) = pulled();
        let shared = shared();
        let mut report = Report::new(&shared);
        report.step(&lib, Step::Previews);
        // As in a library with very many photos, where one count takes seconds.
        report.count_took = Duration::from_secs(2);
        report.shown_at = Instant::now() - Duration::from_secs(10);
        let before = report.counted;
        report.saved(&lib);
        assert_eq!(report.counted, before);
        report.counted_at = Instant::now() - Duration::from_secs(41);
        report.shown_at = Instant::now() - Duration::from_secs(10);
        report.saved(&lib);
        assert_eq!(report.counted, before + 1);
    }

    #[test]
    fn dates_are_not_marked_while_the_drive_is_away() {
        let (_d, mut lib, root, away) = pulled();
        let files = lib.needs_date(10).unwrap();
        assert_eq!(files.len(), 3);
        date_batch(&mut lib, &files, &AtomicBool::new(false)).unwrap();
        assert!(!lib.roots().unwrap()[0].online, "the drive is marked away");
        plug_back(&mut lib, &root, &away);
        assert_eq!(lib.needs_date(10).unwrap().len(), 3, "dates are read again once it is back");
    }

    #[test]
    fn previews_are_not_failed_while_the_drive_is_away() {
        let (_d, mut lib, root, away) = pulled();
        let made: Vec<Made> = lib
            .needs_preview(10)
            .unwrap()
            .iter()
            .map(|f| Made { key: f.key, answer: Answer { small: Some(Err(Fault::Gone)), ..Answer::default() }, content: None, same: false })
            .collect();
        assert_eq!(made.len(), 3);
        save(&mut lib, made).unwrap();
        plug_back(&mut lib, &root, &away);
        assert_eq!(lib.needs_preview(10).unwrap().len(), 3, "previews are made once it is back");
    }
}
