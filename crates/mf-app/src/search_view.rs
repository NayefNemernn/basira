//! Name and type search, run on its own thread so typing never waits for it.

use mf_core::library::{KindFilter, Library};
use mf_core::people::Person;
use mf_core::rows::{rows_from, ClosedRow};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};

#[derive(Clone, Debug, PartialEq)]
pub struct SearchRequest {
    pub text: String,
    pub kind: KindFilter,
}

#[derive(Clone, Debug, Default)]
pub struct SearchResult {
    pub rows: Vec<ClosedRow>,
    /// People with the searched text in their name, at most `PEOPLE`.
    pub people: Vec<Person>,
    /// Files found, at most the limit.
    pub total: usize,
    /// More files match than were shown.
    pub truncated: bool,
}

/// Searches names, folders and text inside files, grouped into closed rows, newest first.
pub fn run_search(lib: &Library, req: &SearchRequest, limit: usize) -> rusqlite::Result<SearchResult> {
    // One more than asked shows whether there are more.
    let mut hits = lib.search(&req.text, req.kind, limit + 1)?;
    let truncated = hits.len() > limit;
    hits.truncate(limit);
    let total = hits.len();
    let mut people = lib.people_named(&req.text)?;
    people.truncate(PEOPLE);
    Ok(SearchResult { rows: rows_from(hits), people, total, truncated })
}

/// People shown at most.
pub const PEOPLE: usize = 8;
/// Results shown at most.
pub const LIMIT: usize = 500;

#[derive(Default)]
struct Slots {
    /// The latest request and its number.
    asked: Option<(u64, SearchRequest)>,
    latest: u64,
    answer: Option<(u64, SearchRequest, SearchResult)>,
    stop: bool,
}

/// A search thread with its own connection. A newer request replaces an older one, and only
/// the answer to the latest request is ever given.
pub struct Searcher {
    slots: Arc<(Mutex<Slots>, Condvar)>,
}

impl Searcher {
    pub fn start(lib_path: PathBuf, password: String) -> Searcher {
        let slots: Arc<(Mutex<Slots>, Condvar)> = Arc::default();
        let inner = slots.clone();
        std::thread::spawn(move || {
            let lib = Library::open(&lib_path, &password).ok();
            loop {
                let (n, req) = {
                    let mut s = inner.0.lock().unwrap_or_else(|e| e.into_inner());
                    loop {
                        if s.stop {
                            return;
                        }
                        if let Some(asked) = s.asked.take() {
                            break asked;
                        }
                        s = inner.1.wait(s).unwrap_or_else(|e| e.into_inner());
                    }
                };
                let result = lib.as_ref().and_then(|lib| run_search(lib, &req, LIMIT).ok()).unwrap_or_default();
                let mut s = inner.0.lock().unwrap_or_else(|e| e.into_inner());
                if n == s.latest {
                    s.answer = Some((n, req, result));
                }
            }
        });
        Searcher { slots }
    }

    pub fn ask(&self, req: SearchRequest) {
        let mut s = self.slots.0.lock().unwrap_or_else(|e| e.into_inner());
        s.latest += 1;
        s.asked = Some((s.latest, req));
        s.answer = None;
        self.slots.1.notify_one();
    }

    /// The answer to the latest request, once, when it is ready.
    pub fn answer(&self) -> Option<(SearchRequest, SearchResult)> {
        let mut s = self.slots.0.lock().unwrap_or_else(|e| e.into_inner());
        let latest = s.latest;
        match s.answer.take() {
            Some((n, req, result)) if n == latest => Some((req, result)),
            _ => None,
        }
    }
}

impl Drop for Searcher {
    fn drop(&mut self) {
        let mut s = self.slots.0.lock().unwrap_or_else(|e| e.into_inner());
        s.stop = true;
        self.slots.1.notify_one();
    }
}
