//! Does all the work of sending on its own thread, with its own library connection: counting
//! what is chosen and copying it into a folder. The window only asks and draws the answers.

use mf_core::chosen::{resolve, Chosen, What};
use mf_core::clean::{cleaning, Cleaning};
use mf_core::copies::{copy_to_folder, CopyDone};
use mf_core::library::Library;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// Progress is told at most this often.
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

#[derive(Clone, Debug)]
pub enum SendAsk {
    /// Count what would be sent.
    Look(What),
    /// Copy it into one new folder inside `inside`.
    Folder { what: What, inside: PathBuf, clean: bool },
    /// Stop the copy that is running. Acts at once.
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
    pub folder: Option<FolderOffer>,
}

#[derive(Clone, Debug)]
pub enum SendAnswer {
    Ready(Summary),
    Copying { done: usize, all: usize },
    Copied(CopyDone),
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
            ended: Arc::default(),
        });
        let inner = shared.clone();
        std::thread::spawn(move || {
            mf_core::background::lower_this_thread();
            let mut lib = Library::open(&lib_path, &password);
            drop(password);
            while let Some((n, ask)) = next(&inner) {
                match &mut lib {
                    Ok(lib) => work(&inner, lib, n, ask),
                    Err(e) => inner.say(n, SendAnswer::Failed(e.to_string())),
                }
            }
            drop(lib);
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
                s.asked.retain(|(_, a)| !matches!(a, SendAsk::Folder { .. }));
            }
            ask => {
                if matches!(ask, SendAsk::Look(_)) {
                    s.asked.retain(|(_, a)| !matches!(a, SendAsk::Look(_)));
                }
                s.asked.push_back((n, ask));
                self.shared.wake.notify_one();
            }
        }
        n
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

fn next(shared: &Shared) -> Option<(u64, SendAsk)> {
    let mut s = shared.slots();
    loop {
        if s.stop {
            return None;
        }
        if let Some(asked) = s.asked.pop_front() {
            return Some(asked);
        }
        s = shared.wake.wait(s).unwrap_or_else(PoisonError::into_inner);
    }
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

fn work(shared: &Shared, lib: &mut Library, n: u64, ask: SendAsk) {
    match ask {
        SendAsk::Look(what) => match look(lib, &what) {
            Ok(s) => shared.say(n, SendAnswer::Ready(s)),
            Err(e) => shared.say(n, SendAnswer::Failed(e.to_string())),
        },
        SendAsk::Folder { what, inside, clean } => {
            shared.cancel.store(false, Ordering::Relaxed);
            let chosen = match resolve(lib, &what) {
                Ok(c) => c,
                Err(e) => return shared.say(n, SendAnswer::Failed(e.to_string())),
            };
            let all = chosen.files.len();
            shared.say(n, SendAnswer::Copying { done: 0, all });
            let mut told = Instant::now();
            let mut last = 0;
            let result = copy_to_folder(lib, &chosen, &inside, clean, &shared.cancel, &mut |done, _| {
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
        SendAsk::Stop => {}
    }
}
