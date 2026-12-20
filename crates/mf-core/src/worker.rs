//! The background scan: lists the added folders, reads dates, then makes previews, newest
//! first, at the lowest priority so the window never waits for it.

use crate::background::{lower_this_thread, this_thread_is_lowered};
use crate::dates::date_inside;
use crate::drives::volume_id;
use crate::library::{FileRow, Library, Root};
use crate::previews::{make_cover, make_small, PreviewError};
use crate::rows::{library_rows, row_files};
use crate::scan::list;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Files handed out to the preview threads at once.
const BATCH: usize = 16;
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
    Stop,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Step {
    #[default]
    Idle,
    Listing,
    Dates,
    Previews,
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
    /// Previews made per second in this scan.
    pub per_second: f32,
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

#[derive(Default)]
struct Control {
    paused: bool,
    stop: bool,
    add: Vec<PathBuf>,
    rescan: bool,
    first: VecDeque<(i64, String)>,
}

impl Control {
    /// New work that should start a fresh scan.
    fn has_new_scan(&self) -> bool {
        self.stop || self.rescan || !self.add.is_empty()
    }
}

struct Shared {
    control: Mutex<Control>,
    wake: Condvar,
    progress: Mutex<Progress>,
    stop_listing: AtomicBool,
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
        let shared = Arc::new(Shared {
            control: Mutex::new(Control { rescan: true, ..Control::default() }),
            wake: Condvar::new(),
            progress: Mutex::new(Progress::default()),
            stop_listing: AtomicBool::new(false),
        });
        let inner = shared.clone();
        let thread = std::thread::Builder::new()
            .name("scan".into())
            .spawn(move || run(&inner, &lib_path, &password, every))
            .ok();
        Worker { shared, thread }
    }

    pub fn send(&self, order: Order) {
        let mut c = self.shared.control();
        match order {
            Order::AddRoot(path) => c.add.push(path),
            Order::Rescan => c.rescan = true,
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
    path: PathBuf,
    wanted: Wanted,
}

struct Made {
    key: i64,
    small: Option<Result<Vec<u8>, PreviewError>>,
    cover: Option<Result<Vec<u8>, PreviewError>>,
}

/// Threads that decode pictures. One on a PC with two cores or fewer, otherwise two.
struct Pool {
    jobs: Option<Sender<Job>>,
    made: Receiver<Made>,
    threads: Vec<JoinHandle<()>>,
    lowered: Arc<AtomicBool>,
}

impl Pool {
    fn new() -> Pool {
        let count = if std::thread::available_parallelism().map_or(1, |n| n.get()) <= 2 { 1 } else { 2 };
        let (jobs, inbox) = channel::<Job>();
        let inbox = Arc::new(Mutex::new(inbox));
        let (done, made) = channel();
        let lowered = Arc::new(AtomicBool::new(true));
        let threads = (0..count)
            .filter_map(|i| {
                let (inbox, done, lowered) = (inbox.clone(), done.clone(), lowered.clone());
                std::thread::Builder::new()
                    .name(format!("previews {i}"))
                    .spawn(move || {
                        lower_this_thread();
                        if !this_thread_is_lowered() {
                            lowered.store(false, Ordering::Relaxed);
                        }
                        loop {
                            let job = inbox.lock().unwrap_or_else(|e| e.into_inner()).recv();
                            let Ok(job) = job else { break };
                            let small = job.wanted.small.then(|| make_small(&job.path));
                            let cover = job.wanted.cover.then(|| make_cover(&job.path));
                            if done.send(Made { key: job.key, small, cover }).is_err() {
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
    previews_started: Option<(Instant, u64)>,
}

impl Report<'_> {
    fn show(&mut self, lib: &Library, force: bool) {
        if !force && self.shown_at.elapsed() < PUBLISH_EVERY {
            return;
        }
        if let Ok((all, previewed, failed)) = lib.photo_counts() {
            self.now.total_photos = all;
            self.now.previewed = previewed;
            self.now.failed = failed;
        }
        if let Ok(roots) = lib.roots() {
            self.now.roots = roots;
        }
        if let Some((since, at_start)) = self.previews_started {
            let secs = since.elapsed().as_secs_f32().max(0.001);
            self.now.per_second = self.now.previewed.saturating_sub(at_start) as f32 / secs;
        }
        self.now.paused = self.shared.control().paused;
        *self.shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = self.now.clone();
        self.shown_at = Instant::now();
    }

    fn step(&mut self, lib: &Library, step: Step) {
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

fn run(shared: &Shared, lib_path: &std::path::Path, password: &str, every: Duration) {
    lower_this_thread();
    let mut report = Report { shared, now: Progress::default(), shown_at: Instant::now(), previews_started: None };
    let mut lib = match Library::open(lib_path, password) {
        Ok(lib) => lib,
        Err(e) => {
            report.now.error = Some(e.to_string());
            *shared.progress.lock().unwrap_or_else(|e| e.into_inner()) = report.now.clone();
            return;
        }
    };
    let pool = Pool::new();
    report.now.low_priority = this_thread_is_lowered() && pool.lowered.load(Ordering::Relaxed);
    loop {
        let (adds, rescan) = {
            let mut c = shared.control();
            while !c.has_new_scan() {
                drop(c);
                report.step(&lib, Step::Idle);
                c = shared.control();
                if c.has_new_scan() {
                    break;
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
            let rescan = std::mem::take(&mut c.rescan);
            (std::mem::take(&mut c.add), rescan)
        };
        for path in adds {
            let _ = lib.add_root(&path, volume_id(&path));
        }
        let _ = rescan;
        if scan(shared, &mut lib, &pool, &mut report).is_err() {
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
fn scan(shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report) -> rusqlite::Result<()> {
    // 1. List every added folder.
    report.now.listed = 0;
    report.now.dated = 0;
    report.step(lib, Step::Listing);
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
        report.saved(lib);
        if shared.control().stop {
            return Ok(());
        }
    }
    if shared.control().has_new_scan() {
        return Ok(());
    }

    // 2. Look inside photos and videos whose only date is the file date.
    report.step(lib, Step::Dates);
    loop {
        if hold(shared, report, lib) {
            return Ok(());
        }
        let files = lib.needs_date(DATE_BATCH)?;
        if files.is_empty() {
            break;
        }
        report.now.dated += date_batch(lib, &files, &shared.stop_listing)?;
        report.saved(lib);
    }

    // 3. Previews: a folder asked for first, then one photo and the cover of every row, then
    //    every other photo, newest first.
    report.previews_started = Some((Instant::now(), lib.photo_counts().map_or(0, |c| c.1)));
    report.step(lib, Step::Previews);
    if row_pass(shared, lib, pool, report, true)? {
        return Ok(());
    }
    loop {
        if folders_first(shared, lib, pool, report)? {
            return Ok(());
        }
        let files = lib.needs_preview(BATCH)?;
        if files.is_empty() {
            break;
        }
        let jobs = files.iter().filter_map(|f| job(lib, f, Wanted { small: true, cover: false })).collect();
        save(lib, pool.run(jobs))?;
        report.saved(lib);
    }
    // The photo a row shows first can change as previews are made, so make missing covers last.
    if row_pass(shared, lib, pool, report, false)? {
        return Ok(());
    }
    report.now.focus = None;
    Ok(())
}

/// Goes through every row and makes the cover of the photo it shows first. With `start`,
/// rows that have no preview at all get one for their oldest photo, which they show first.
/// Returns true if the scan should start again.
fn row_pass(shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report, start: bool) -> rusqlite::Result<bool> {
    let mut offset = 0;
    loop {
        if folders_first(shared, lib, pool, report)? {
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
            if folders_first(shared, lib, pool, report)? {
                return Ok(true);
            }
            let part: Vec<Job> = jobs.drain(..jobs.len().min(BATCH)).collect();
            save(lib, pool.run(part))?;
            report.saved(lib);
        }
    }
}

/// Does the folders asked for first. Returns true if the scan should start again.
fn folders_first(shared: &Shared, lib: &mut Library, pool: &Pool, report: &mut Report) -> rusqlite::Result<bool> {
    loop {
        if hold(shared, report, lib) {
            return Ok(true);
        }
        let Some((root, folder)) = shared.control().first.front().cloned() else {
            return Ok(false);
        };
        let files = lib.needs_preview_in(root, &folder, BATCH)?;
        if files.is_empty() {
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
    lib.full_path(file).ok().map(|path| Job { key: file.key, path, wanted })
}

fn save(lib: &mut Library, made: Vec<Made>) -> rusqlite::Result<()> {
    let (mut small, mut covers, mut failed) = (Vec::new(), Vec::new(), Vec::new());
    for m in made {
        match m.small {
            Some(Ok(bytes)) => small.push((m.key, bytes)),
            // Gone with its drive: left as it is, to be made once the drive is back.
            Some(Err(PreviewError::Gone)) if gone_with_drive(lib, m.key)? => {}
            Some(Err(_)) => failed.push(m.key),
            None => {}
        }
        match m.cover {
            Some(Ok(bytes)) => covers.push((m.key, bytes)),
            // A photo whose small preview was made but whose cover was not keeps the preview.
            Some(Err(PreviewError::Gone)) | Some(Err(_)) | None => {}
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
            .map(|f| Made { key: f.key, small: Some(Err(PreviewError::Gone)), cover: None })
            .collect();
        assert_eq!(made.len(), 3);
        save(&mut lib, made).unwrap();
        plug_back(&mut lib, &root, &away);
        assert_eq!(lib.needs_preview(10).unwrap().len(), 3, "previews are made once it is back");
    }
}
