//! Does all the work of sending on its own thread, with its own library connection: counting
//! what is chosen and copying it into a folder. The window only asks and draws the answers.

use mf_core::chosen::{resolve, Chosen, What};
use mf_core::clean::{clean_file, cleaning, smaller, Cleaning};
use mf_core::copies::{copy_to_folder, safe_name, CopyDone};
use mf_core::library::{FileRow, Kind, Library};
pub use mf_send::SendState;
use mf_send::{Ipv4Addr, Item, ItemKind, ReadSeek, Sending, Source};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Progress is told at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);
/// The most files for one QR code. A folder has no limit.
pub const MOST_FILES: usize = 2_000;
/// Larger files cannot go by QR code. To be set after trying real phones.
pub const MOST_BYTES: u64 = 500_000_000;
/// How long a QR code works.
pub const LIFE: Duration = Duration::from_secs(10 * 60);
/// While a code is shown, the panel hears how it goes this often.
const WATCH_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Debug)]
pub enum SendAsk {
    /// Count what would be sent.
    Look(What),
    /// Copy it into one new folder inside `inside`.
    Folder { what: What, inside: PathBuf, clean: bool },
    /// Show a QR code for a phone. `address` picks among this computer's private addresses.
    Phone { what: What, smaller: bool, clean: bool, address: usize },
    /// Stop the copy or the sending that is running. Acts at once.
    Stop,
}

/// "Whole folder" offered on an event: the folder with its subfolders.
#[derive(Clone, Debug, PartialEq)]
pub struct FolderOffer {
    pub what: What,
    pub title: String,
    pub files: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Summary {
    pub title: String,
    pub files: usize,
    pub bytes: u64,
    pub away: usize,
    pub cloud: usize,
    /// Videos, documents and other files: sent as they are.
    pub as_they_are: usize,
    /// Photos whose details cannot be removed, such as HEIC.
    pub cannot_clean: usize,
    /// Files above the largest size a phone takes.
    pub too_large: usize,
    pub folder: Option<FolderOffer>,
}

#[derive(Clone, Debug)]
pub enum SendAnswer {
    Ready(Summary),
    Copying { done: usize, all: usize },
    Copied(CopyDone),
    /// The QR code is shown. `link` is only for checking: the screen shows the code alone.
    Showing { qr: Vec<Vec<bool>>, link: String, addresses: usize },
    /// How the sending goes; the last one has `ended`.
    State(SendState),
    /// In words for the user. Never holds a name or a path.
    Failed(String),
}

fn summary(chosen: &Chosen) -> Summary {
    let mut s = Summary {
        title: chosen.title.clone(),
        files: chosen.files.len(),
        bytes: chosen.bytes,
        away: chosen.away,
        cloud: chosen.cloud,
        ..Summary::default()
    };
    for f in &chosen.files {
        if f.size > MOST_BYTES {
            s.too_large += 1;
        }
        match cleaning(f) {
            Cleaning::AsItIs => s.as_they_are += 1,
            Cleaning::Cannot => s.cannot_clean += 1,
            Cleaning::Can => {}
        }
    }
    s
}

#[derive(Default)]
struct Slots {
    asked: VecDeque<(u64, SendAsk)>,
    latest: u64,
    answers: Vec<(u64, SendAnswer)>,
    stop: bool,
}

struct Shared {
    slots: Mutex<Slots>,
    wake: Condvar,
    /// Stops the copy that is running.
    cancel: AtomicBool,
    /// Ends the sending that is running.
    stop_phone: AtomicBool,
    /// Copies running on their own threads.
    copies: std::sync::atomic::AtomicUsize,
    /// The user allowed sending to phones.
    allowed: AtomicBool,
    /// Addresses to use instead of this computer's, for tests.
    addresses: Mutex<Option<Vec<Ipv4Addr>>>,
    /// The thread has finished.
    ended: Arc<AtomicBool>,
}

impl Shared {
    fn slots(&self) -> MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_else(PoisonError::into_inner)
    }
    fn say(&self, n: u64, a: SendAnswer) {
        self.slots().answers.push((n, a));
    }
}

pub struct SendDesk {
    shared: Arc<Shared>,
}

impl SendDesk {
    pub fn start(lib_path: PathBuf, password: String) -> SendDesk {
        let shared = Arc::new(Shared {
            slots: Mutex::default(),
            wake: Condvar::new(),
            cancel: AtomicBool::new(false),
            stop_phone: AtomicBool::new(false),
            copies: Default::default(),
            allowed: AtomicBool::new(false),
            addresses: Mutex::new(None),
            ended: Arc::default(),
        });
        let inner = shared.clone();
        std::thread::spawn(move || {
            mf_core::background::lower_this_thread();
            let mut lib = Library::open(&lib_path, &password);
            let mut desk = Desk { lib_path, password, phone: None };
            loop {
                let wait = desk.phone.as_ref().map(|_| WATCH_EVERY);
                match next(&inner, wait) {
                    Next::End => break,
                    Next::Ask(n, ask) => match &mut lib {
                        Ok(lib) => work(&inner, lib, &mut desk, n, ask),
                        Err(e) => inner.say(n, SendAnswer::Failed(e.to_string())),
                    },
                    Next::Nothing => {}
                }
                watch(&inner, &mut desk);
            }
            // Lock or closing: the port closes here.
            drop(desk);
            drop(lib);
            // A copy stops after the piece it is writing.
            while inner.copies.load(Ordering::Relaxed) > 0 {
                std::thread::sleep(Duration::from_millis(5));
            }
            inner.ended.store(true, Ordering::Relaxed);
        });
        SendDesk { shared }
    }

    /// Asks and returns the question's number. Only the newest `Look` waits; `Stop` acts at once.
    pub fn ask(&self, ask: SendAsk) -> u64 {
        let mut s = self.shared.slots();
        s.latest += 1;
        let n = s.latest;
        match ask {
            SendAsk::Stop => {
                self.shared.cancel.store(true, Ordering::Relaxed);
                self.shared.stop_phone.store(true, Ordering::Relaxed);
                s.asked.retain(|(_, a)| !matches!(a, SendAsk::Folder { .. } | SendAsk::Phone { .. }));
                self.shared.wake.notify_one();
            }
            ask => {
                if matches!(ask, SendAsk::Phone { .. }) {
                    self.shared.stop_phone.store(false, Ordering::Relaxed);
                }
                if matches!(ask, SendAsk::Look(_)) {
                    s.asked.retain(|(_, a)| !matches!(a, SendAsk::Look(_)));
                }
                s.asked.push_back((n, ask));
                self.shared.wake.notify_one();
            }
        }
        n
    }

    /// Whether the user allowed sending to phones. Turning it off also ends a sending.
    pub fn allow_phones(&self, allowed: bool) {
        self.shared.allowed.store(allowed, Ordering::Relaxed);
        if !allowed {
            self.shared.stop_phone.store(true, Ordering::Relaxed);
            self.shared.wake.notify_one();
        }
    }

    /// Ends the sending, if one runs, and nothing else.
    pub fn stop_phone(&self) {
        self.shared.stop_phone.store(true, Ordering::Relaxed);
        self.shared.wake.notify_one();
    }

    /// Uses these addresses instead of this computer's. For tests.
    pub fn use_addresses(&self, list: Vec<Ipv4Addr>) {
        *self.shared.addresses.lock().unwrap_or_else(PoisonError::into_inner) = Some(list);
    }

    /// The answers that arrived since the last call, with the number of their question.
    pub fn answers(&self) -> Vec<(u64, SendAnswer)> {
        std::mem::take(&mut self.shared.slots().answers)
    }

    /// Becomes true when the desk's thread has finished, after it was dropped.
    pub fn ended(&self) -> Arc<AtomicBool> {
        self.shared.ended.clone()
    }
}

impl Drop for SendDesk {
    /// Locking or closing: a copy stops after the piece it is writing.
    fn drop(&mut self) {
        self.shared.cancel.store(true, Ordering::Relaxed);
        self.shared.slots().stop = true;
        self.shared.wake.notify_one();
    }
}

enum Next {
    Ask(u64, SendAsk),
    /// Time to look at the sending again.
    Nothing,
    End,
}

/// The next question; waits at most `wait` when it is given.
fn next(shared: &Shared, wait: Option<Duration>) -> Next {
    let mut s = shared.slots();
    loop {
        if s.stop {
            return Next::End;
        }
        if let Some((n, ask)) = s.asked.pop_front() {
            return Next::Ask(n, ask);
        }
        if shared.stop_phone.load(Ordering::Relaxed) && wait.is_some() {
            return Next::Nothing;
        }
        match wait {
            Some(w) => {
                let (again, waited) = shared.wake.wait_timeout(s, w).unwrap_or_else(PoisonError::into_inner);
                s = again;
                if waited.timed_out() {
                    return Next::Nothing;
                }
            }
            None => s = shared.wake.wait(s).unwrap_or_else(PoisonError::into_inner),
        }
    }
}

struct Desk {
    lib_path: PathBuf,
    /// Opens a second connection for the phone's previews.
    password: String,
    /// The sending, the question it answers and what the panel was last told.
    phone: Option<(u64, Sending, SendState)>,
}

/// Tells the panel how the sending goes, and ends it when it is over or stopped.
fn watch(shared: &Shared, desk: &mut Desk) {
    if shared.stop_phone.swap(false, Ordering::Relaxed) {
        if let Some((n, sending, last)) = desk.phone.take() {
            sending.stop();
            shared.say(n, SendAnswer::State(SendState { ended: true, ..last }));
        }
    }
    let Some((n, sending, last)) = &mut desk.phone else { return };
    let now = sending.state();
    let seconds = |s: &SendState| s.left.as_secs();
    if (now.connected, now.sent, seconds(&now), now.ended) != (last.connected, last.sent, seconds(last), last.ended) {
        *last = now;
        shared.say(*n, SendAnswer::State(now));
    }
    if now.ended {
        desk.phone = None;
    }
}

/// How a file goes to the phone.
#[derive(Clone, Copy, PartialEq)]
enum Way {
    AsItIs,
    Clean,
    Smaller,
}

/// A file's size and modified time when the code was made.
type Pin = (u64, Option<std::time::SystemTime>);

fn pin(meta: &std::fs::Metadata) -> Pin {
    (meta.len(), meta.modified().ok())
}

struct Phone {
    /// A file that changed after the code was made is refused, so the phone never gets pieces
    /// of two versions, and no piece is ever locked twice with other bytes.
    files: Vec<(FileRow, PathBuf, Way, Item, Pin)>,
    lib: Mutex<Option<Library>>,
    /// The last file made in memory, since each piece is asked for on its own.
    made: Mutex<Option<(usize, Arc<Vec<u8>>)>>,
}

/// Bytes kept in memory, readable as a file.
struct Shared8(Arc<Vec<u8>>);
impl AsRef<[u8]> for Shared8 {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}

impl Source for Phone {
    fn list(&self) -> Vec<Item> {
        self.files.iter().map(|f| f.3.clone()).collect()
    }
    fn preview(&self, i: usize) -> Option<Vec<u8>> {
        let key = self.files.get(i)?.0.key;
        self.lib.lock().unwrap_or_else(PoisonError::into_inner).as_ref()?.preview(key).ok().flatten()
    }
    fn open(&self, i: usize) -> std::io::Result<(Box<dyn ReadSeek>, u64)> {
        let (row, path, way, _, pinned) = self.files.get(i).ok_or(std::io::ErrorKind::NotFound)?;
        let changed = || std::io::Error::other("the file changed");
        if *way == Way::AsItIs {
            let f = std::fs::File::open(path)?;
            if pin(&f.metadata()?) != *pinned {
                return Err(changed());
            }
            let len = pinned.0;
            return Ok((Box::new(f), len));
        }
        if pin(&std::fs::metadata(path)?) != *pinned {
            return Err(changed());
        }
        let mut made = self.made.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = match &*made {
            Some((at, b)) if *at == i => b.clone(),
            _ => {
                let b = match way {
                    Way::Smaller => smaller(path).ok().or_else(|| clean_file(row, path).map(|c| c.0)),
                    _ => clean_file(row, path).map(|c| c.0),
                };
                let b = Arc::new(b.ok_or(std::io::ErrorKind::InvalidData)?);
                *made = Some((i, b.clone()));
                b
            }
        };
        let len = bytes.len() as u64;
        Ok((Box::new(std::io::Cursor::new(Shared8(bytes))), len))
    }
}

fn looks_cleanable(path: &std::path::Path) -> bool {
    use std::io::Read;
    let mut head = [0u8; 12];
    let read = std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut head));
    read.is_ok() && (head.starts_with(&[0xFF, 0xD8]) || head.starts_with(b"\x89PNG") || (&head[..4] == b"RIFF" && &head[8..] == b"WEBP"))
}

/// The name the phone sees: safe everywhere, ".jpg" when the photo became a JPEG.
fn phone_name(row: &FileRow, way: Way) -> String {
    let ending = row.name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    let becomes_jpeg = way == Way::Smaller || (way == Way::Clean && !["jpg", "jpeg", "png", "webp"].contains(&ending.as_str()));
    let name = if becomes_jpeg {
        format!("{}.jpg", row.name.rsplit_once('.').map_or(row.name.as_str(), |(s, _)| s))
    } else {
        row.name.clone()
    };
    safe_name(&name)
}

fn start_phone(shared: &Shared, lib: &Library, desk: &mut Desk, what: &What, small: bool, clean: bool, address: usize) -> Result<SendAnswer, String> {
    if !shared.allowed.load(Ordering::Relaxed) {
        return Err("Sending to phones is turned off. Turn it on in Settings.".into());
    }
    let chosen = resolve(lib, what).map_err(|e| e.to_string())?;
    let mut files = Vec::new();
    for row in chosen.files {
        if row.size > MOST_BYTES {
            continue;
        }
        let way = match (row.kind, cleaning(&row), clean, small) {
            (Kind::Photo, Cleaning::Cannot, true, _) => continue,
            (Kind::Photo, Cleaning::Cannot, false, _) => Way::AsItIs,
            (Kind::Photo, _, _, true) => Way::Smaller,
            (Kind::Photo, _, true, false) => Way::Clean,
            _ => Way::AsItIs,
        };
        // A photo that must be cleaned but cannot be understood is left out, never sent as it is.
        let Ok(path) = lib.full_path(&row) else { continue };
        if way == Way::Clean && row.name.rsplit_once('.').is_some_and(|(_, e)| ["jpg", "jpeg", "png", "webp"].contains(&e.to_ascii_lowercase().as_str())) {
            // Only the first bytes are read here, so a large selection starts quickly. A photo
            // that fails to clean later fails alone, and is still never sent as it is.
            if !looks_cleanable(&path) {
                continue;
            }
        }
        let kind = match row.kind {
            Kind::Photo => ItemKind::Photo,
            Kind::Video => ItemKind::Video,
            _ => ItemKind::Other,
        };
        let item = Item { name: phone_name(&row, way), bytes: row.size, kind };
        let Ok(meta) = std::fs::metadata(&path) else { continue };
        files.push((row, path, way, item, pin(&meta)));
    }
    if files.len() > MOST_FILES {
        return Err("More than 2,000 files cannot go by QR code. Use Save to a folder.".into());
    }
    if files.is_empty() {
        return Err("None of these files can go to a phone.".into());
    }
    let list = shared.addresses.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_else(mf_send::addresses);
    let Some(chosen_address) = list.get(address % list.len().max(1)).copied() else {
        return Err("This computer is not on a network. Connect it to the phone's Wi-Fi, or start its hotspot.".into());
    };
    // Only one sending at a time.
    if let Some((_, old, _)) = desk.phone.take() {
        old.stop();
    }
    let previews = Library::open(&desk.lib_path, &desk.password).ok();
    let source = Arc::new(Phone { files, lib: Mutex::new(previews), made: Mutex::new(None) });
    let sending = mf_send::start(source, chosen_address, LIFE).map_err(|e| format!("Sending could not start: {}", e.kind()))?;
    let link = sending.link();
    let state = sending.state();
    let qr = mf_send::qr::qr(&link);
    desk.phone = Some((0, sending, state));
    Ok(SendAnswer::Showing { qr, link, addresses: list.len() })
}

fn look(lib: &Library, what: &What) -> rusqlite::Result<Summary> {
    let chosen = resolve(lib, what)?;
    let mut s = summary(&chosen);
    if let What::Event(row) = what {
        let whole = What::Folder { root: row.root, rel: row.folder.clone() };
        let folder = resolve(lib, &whole)?;
        if folder.files.len() > chosen.files.len() {
            s.folder = Some(FolderOffer { what: whole, title: folder.title, files: folder.files.len() });
        }
    }
    Ok(s)
}

fn copy(shared: &Shared, lib: &mut Library, n: u64, what: &What, inside: &std::path::Path, clean: bool) {
    let chosen = match resolve(lib, what) {
        Ok(c) => c,
        Err(e) => return shared.say(n, SendAnswer::Failed(e.to_string())),
    };
    let all = chosen.files.len();
    shared.say(n, SendAnswer::Copying { done: 0, all });
    let mut told = Instant::now();
    let mut last = 0;
    let result = copy_to_folder(lib, &chosen, inside, clean, &shared.cancel, &mut |done, _| {
        if done != last && (told.elapsed() >= PROGRESS_EVERY || done == all) {
            told = Instant::now();
            last = done;
            shared.say(n, SendAnswer::Copying { done, all });
        }
    });
    match result {
        Ok(done) => shared.say(n, SendAnswer::Copied(done)),
        Err(e) => shared.say(n, SendAnswer::Failed(e.to_string())),
    }
}

fn work(shared: &Arc<Shared>, lib: &mut Library, desk: &mut Desk, n: u64, ask: SendAsk) {
    match ask {
        SendAsk::Phone { what, smaller, clean, address } => match start_phone(shared, lib, desk, &what, smaller, clean, address) {
            Ok(showing) => {
                if let Some(p) = &mut desk.phone {
                    p.0 = n;
                }
                shared.say(n, showing);
            }
            Err(why) => shared.say(n, SendAnswer::Failed(why)),
        },
        SendAsk::Look(what) => match look(lib, &what) {
            Ok(s) => shared.say(n, SendAnswer::Ready(s)),
            Err(e) => shared.say(n, SendAnswer::Failed(e.to_string())),
        },
        SendAsk::Folder { what, inside, clean } => {
            // A copy can take an hour: it gets its own thread and library connection, so
            // counting and phones never wait for it.
            shared.cancel.store(false, Ordering::Relaxed);
            shared.copies.fetch_add(1, Ordering::Relaxed);
            let (shared, lib_path, password) = (shared.clone(), desk.lib_path.clone(), desk.password.clone());
            std::thread::spawn(move || {
                mf_core::background::lower_this_thread();
                match Library::open(&lib_path, &password) {
                    Ok(mut lib) => copy(&shared, &mut lib, n, &what, &inside, clean),
                    Err(e) => shared.say(n, SendAnswer::Failed(e.to_string())),
                }
                shared.copies.fetch_sub(1, Ordering::Relaxed);
            });
        }
        SendAsk::Stop => {}
    }
}
