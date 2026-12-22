//! Answers everything about faces on its own thread, with its own library connection and helper,
//! so neither the window nor the scan is ever waited for: photo searches, people, corrections.

use mf_core::engine::Look;
use mf_core::face_store::FaceStore;
use mf_core::grouping::{place_faces, unsure, Levels};
use mf_core::helper::{Ask, Fault, FoundFace, Helper, HelperCommand};
use mf_core::library::{FileRow, Library};
use mf_core::people::{Edit, Person, Snapshot};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

/// The most faces one photo search returns.
const MOST: usize = 5_000;
/// Faces offered under "Not sure".
const UNSURE: usize = 50;
/// The longest the searched photo may take.
const PHOTO_LIMIT: Duration = Duration::from_secs(60);
/// The helper ends after this long without a search.
const HELPER_REST: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub enum FaceAsk {
    /// Look for the person in this photo.
    Photo(PathBuf),
    /// The photo had several faces: look for this one.
    Look(usize),
    People { everyone: bool },
    Person(i64),
    Edit(Edit),
    /// Names a person, unless another already has that name: then `SameName` asks first.
    Name(i64, String),
    /// Takes back the last correction.
    Undo,
    /// Measures how well faces are told apart and writes it to this file. Numbers only.
    Report(PathBuf),
    /// All face data is being deleted: nothing of it may stay in memory here.
    Forget,
}

impl FaceAsk {
    /// Changes something, so it is always done, in order.
    fn changes(&self) -> bool {
        matches!(self, FaceAsk::Edit(_) | FaceAsk::Name(..) | FaceAsk::Undo | FaceAsk::Forget | FaceAsk::Report(_))
    }
}

#[derive(Clone, Debug)]
pub enum FaceAnswer {
    /// Several faces were found, at these places. The user picks one with `Look`.
    Faces(Vec<[f32; 4]>),
    /// The searched photo itself, as JPEG. Comes before `Faces` and after `Found`.
    Picture(Vec<u8>),
    NoFace,
    CannotOpen,
    /// The known faces are still being read. Ask again soon.
    GettingReady,
    Found(PhotoResult),
    People(Vec<Person>),
    Person(PersonPage),
    /// Faces that may be this person. Comes after `Person`, because it takes longer.
    Unsure(i64, Vec<ScoredFile>),
    NoSuchPerson,
    /// The correction is saved. Holds the new person made by it, if any.
    Edited(Option<i64>),
    /// Someone else has this name. Nothing was changed.
    SameName { person: i64, name: String, other: Person },
    Undone,
    NothingToUndo,
    Reported,
    Failed(String),
}

/// A file with a face in it that looks like the one searched for.
#[derive(Clone, Debug)]
pub struct ScoredFile {
    pub file: FileRow,
    pub face: i64,
    pub score: f32,
    /// Where the face is, as shares of the picture.
    pub place: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct PhotoResult {
    /// Where the searched face is in the searched photo.
    pub place: [f32; 4],
    /// Every file at or above the "possible" level, best first.
    pub files: Vec<ScoredFile>,
    /// The person most of the best matches belong to.
    pub person: Option<Person>,
}

#[derive(Clone, Debug)]
pub struct PersonFile {
    pub file: FileRow,
    /// This person's faces in the file: normally one.
    pub faces: Vec<i64>,
    pub place: [f32; 4],
    /// The user confirmed all of them.
    pub sure: bool,
}

#[derive(Clone, Debug)]
pub struct PersonPage {
    pub person: Person,
    pub picture: Option<Vec<u8>>,
    /// Newest first.
    pub files: Vec<PersonFile>,
}

#[derive(Default)]
struct Slots {
    asked: VecDeque<(u64, FaceAsk)>,
    latest: u64,
    answers: Vec<(u64, FaceAnswer)>,
    stop: bool,
    /// A correction is being saved right now.
    correcting: bool,
}

type Shared = Arc<(Mutex<Slots>, Condvar)>;

fn slots(shared: &Shared) -> MutexGuard<'_, Slots> {
    shared.0.lock().unwrap_or_else(PoisonError::into_inner)
}

pub struct FaceDesk {
    shared: Shared,
}

impl FaceDesk {
    /// Without a helper everything works but the photo search.
    pub fn start(lib_path: PathBuf, password: String, store: Arc<FaceStore>, helper: Option<HelperCommand>, levels: Levels) -> FaceDesk {
        let shared: Shared = Arc::default();
        let inner = shared.clone();
        std::thread::spawn(move || {
            let lib = Library::open(&lib_path, &password);
            drop(password);
            let mut desk = Desk { lib, store, levels, helper: helper.map(|c| Helper::new(c, PHOTO_LIMIT)), looked: Vec::new(), undo: None };
            while let Some((n, ask)) = next(&inner, &mut desk) {
                desk.answer(ask, &mut |a| slots(&inner).answers.push((n, a)));
                slots(&inner).correcting = false;
            }
        });
        FaceDesk { shared }
    }

    /// Asks a question and returns its number. Corrections are all made, in order. Of the other
    /// questions only the newest waits: the page of an older one is no longer shown.
    pub fn ask(&self, ask: FaceAsk) -> u64 {
        let mut s = slots(&self.shared);
        s.latest += 1;
        let n = s.latest;
        if !ask.changes() {
            s.asked.retain(|(_, a)| a.changes());
        }
        s.asked.push_back((n, ask));
        self.shared.1.notify_one();
        n
    }

    /// Waits until every correction asked for is saved, but not longer than `limit`: before the
    /// program ends. Returns whether they are.
    pub fn settle(&self, limit: Duration) -> bool {
        let start = Instant::now();
        loop {
            let s = slots(&self.shared);
            if !s.correcting && !s.asked.iter().any(|(_, a)| a.changes()) {
                return true;
            }
            drop(s);
            if start.elapsed() >= limit {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// The answers that arrived since the last call, with the number of their question.
    pub fn answers(&self) -> Vec<(u64, FaceAnswer)> {
        std::mem::take(&mut slots(&self.shared).answers)
    }
}

impl Drop for FaceDesk {
    fn drop(&mut self) {
        slots(&self.shared).stop = true;
        self.shared.1.notify_one();
    }
}

/// The next question, or `None` at the end. Corrections already asked for are still made.
fn next(shared: &Shared, desk: &mut Desk) -> Option<(u64, FaceAsk)> {
    let mut s = slots(shared);
    loop {
        if s.stop {
            s.asked.retain(|(_, a)| a.changes());
        }
        if let Some(asked) = s.asked.pop_front() {
            s.correcting = asked.1.changes();
            return Some(asked);
        }
        if s.stop {
            return None;
        }
        let (again, waited) = shared.1.wait_timeout(s, HELPER_REST).unwrap_or_else(PoisonError::into_inner);
        s = again;
        if waited.timed_out() {
            if let Some(h) = &mut desk.helper {
                h.close();
            }
        }
    }
}

struct Desk {
    lib: Result<Library, mf_core::library::OpenError>,
    store: Arc<FaceStore>,
    levels: Levels,
    helper: Option<Helper>,
    /// The faces of the photo searched last.
    looked: Vec<FoundFace>,
    /// How things were before the last correction.
    undo: Option<Snapshot>,
}

fn place_of(f: &FoundFace) -> [f32; 4] {
    [f.face.x, f.face.y, f.face.w, f.face.h]
}

impl Desk {
    fn answer(&mut self, ask: FaceAsk, say: &mut dyn FnMut(FaceAnswer)) {
        let lib = match &mut self.lib {
            Ok(lib) => lib,
            Err(e) => return say(FaceAnswer::Failed(e.to_string())),
        };
        // The scan tunes the levels as the user confirms people.
        if let Ok(levels) = lib.levels() {
            self.levels = levels;
        }
        let done = match ask {
            FaceAsk::Photo(path) => {
                photo(&self.store, &mut self.helper, &mut self.looked, lib, &self.levels, &path, say)
            }
            FaceAsk::Look(i) => match self.looked.get(i) {
                Some(face) => search(lib, &self.store, &self.levels, face).map(|r| say(FaceAnswer::Found(r))),
                None => return say(FaceAnswer::NoFace),
            },
            FaceAsk::People { everyone } => lib.people(everyone).map(|p| say(FaceAnswer::People(p))),
            FaceAsk::Person(id) => person(lib, &self.store, &self.levels, id, say),
            FaceAsk::Edit(edit) => {
                correct(lib, &self.store, &self.levels, &edit, &mut self.undo).map(|made| say(FaceAnswer::Edited(made)))
            }
            FaceAsk::Name(person, name) => match lib.same_name(&name, person) {
                Ok(Some(other)) => return say(FaceAnswer::SameName { person, name, other }),
                Ok(None) => correct(lib, &self.store, &self.levels, &Edit::Name(person, name), &mut self.undo)
                    .map(|made| say(FaceAnswer::Edited(made))),
                Err(e) => Err(e),
            },
            FaceAsk::Forget => {
                self.undo = None;
                self.looked.clear();
                return;
            }
            FaceAsk::Report(path) => match mf_core::accuracy::report(lib) {
                Ok(text) => return say(match std::fs::write(&path, text) {
                    Ok(()) => FaceAnswer::Reported,
                    Err(e) => FaceAnswer::Failed(format!("The report could not be saved: {e}")),
                }),
                Err(e) => Err(e),
            },
            FaceAsk::Undo => match self.undo.take() {
                Some(before) => lib.restore(&before).map(|()| say(FaceAnswer::Undone)),
                None => return say(FaceAnswer::NothingToUndo),
            },
        };
        if let Err(e) = done {
            say(FaceAnswer::Failed(format!("The library could not be read or changed: {e}")));
        }
    }
}

fn photo(
    store: &FaceStore, helper: &mut Option<Helper>, looked: &mut Vec<FoundFace>, lib: &Library, levels: &Levels, path: &Path,
    say: &mut dyn FnMut(FaceAnswer),
) -> rusqlite::Result<()> {
    looked.clear();
    if !store.is_ready() {
        say(FaceAnswer::GettingReady);
        return Ok(());
    }
    let Some(helper) = helper else {
        say(FaceAnswer::Failed("The face files are missing or damaged. Unzip Basira again.".into()));
        return Ok(());
    };
    let ask = Ask { path: path.to_path_buf(), faces: Some(Look::Once), ..Ask::default() };
    match helper.ask(&ask).faces {
        Some(Ok(faces)) => *looked = faces,
        Some(Err(Fault::AiMissing(why) | Fault::NoHelper(why))) => {
            say(FaceAnswer::Failed(format!("Faces cannot be found right now: {why}")));
            return Ok(());
        }
        _ => {
            say(FaceAnswer::CannotOpen);
            return Ok(());
        }
    }
    match looked.as_slice() {
        [] => {
            say(FaceAnswer::NoFace);
            return Ok(());
        }
        [one] => say(FaceAnswer::Found(search(lib, store, levels, one)?)),
        several => {
            // The user picks a face in the picture, so it must be there first.
            match helper.ask(&Ask { path: path.to_path_buf(), cover: true, ..Ask::default() }).cover {
                Some(Ok(jpeg)) => {
                    say(FaceAnswer::Picture(jpeg));
                    say(FaceAnswer::Faces(several.iter().map(place_of).collect()));
                }
                _ => say(FaceAnswer::CannotOpen),
            }
            return Ok(());
        }
    }
    // Shown beside the results, which need not wait for it.
    if let Some(Ok(jpeg)) = helper.ask(&Ask { path: path.to_path_buf(), cover: true, ..Ask::default() }).cover {
        say(FaceAnswer::Picture(jpeg));
    }
    Ok(())
}

/// A known face with its file, unless either is gone.
fn scored(lib: &Library, face: i64, score: f32) -> rusqlite::Result<Option<(ScoredFile, Option<i64>)>> {
    let Some(f) = lib.face(face)? else { return Ok(None) };
    Ok(lib.get(f.file)?.map(|file| (ScoredFile { file, face, score, place: f.place }, f.person)))
}

fn search(lib: &Library, store: &FaceStore, levels: &Levels, face: &FoundFace) -> rusqlite::Result<PhotoResult> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut best_people: Vec<Option<i64>> = Vec::new();
    for hit in store.near(&face.print, MOST, 2, levels.possible) {
        let Some((found, person)) = scored(lib, hit.face as i64, hit.score)? else { continue };
        if hit.score >= levels.strong && best_people.len() < 10 {
            best_people.push(person);
        }
        // Best first, so the first face of a file is its best.
        if seen.insert(found.file.key) {
            files.push(found);
        }
    }
    let mut votes: HashMap<i64, usize> = HashMap::new();
    for p in best_people.iter().flatten() {
        *votes.entry(*p).or_default() += 1;
    }
    let person = match votes.into_iter().find(|(_, n)| n * 2 > best_people.len()) {
        Some((id, _)) => lib.people(true)?.into_iter().find(|p| p.id == id),
        None => None,
    };
    Ok(PhotoResult { place: place_of(face), files, person })
}

fn person(lib: &Library, store: &FaceStore, levels: &Levels, id: i64, say: &mut dyn FnMut(FaceAnswer)) -> rusqlite::Result<()> {
    let Some(person) = lib.person(id)? else {
        say(FaceAnswer::NoSuchPerson);
        return Ok(());
    };
    let mut faces: HashMap<i64, Vec<mf_core::people::StoredFace>> = HashMap::new();
    for f in lib.faces_of_person(id)? {
        faces.entry(f.file).or_default().push(f);
    }
    let files = lib
        .person_files(id)?
        .into_iter()
        .filter_map(|file| {
            let faces = faces.remove(&file.key)?;
            Some(PersonFile { place: faces[0].place, sure: faces.iter().all(|f| f.sure), faces: faces.iter().map(|f| f.id).collect(), file })
        })
        .collect();
    say(FaceAnswer::Person(PersonPage { person, picture: lib.person_picture(id)?, files }));
    let mut maybe = Vec::new();
    for (face, score) in unsure(lib, store, id, levels, UNSURE)? {
        maybe.extend(scored(lib, face, score)?.map(|s| s.0));
    }
    say(FaceAnswer::Unsure(id, maybe));
    Ok(())
}

fn correct(
    lib: &mut Library, store: &FaceStore, levels: &Levels, edit: &Edit, undo: &mut Option<Snapshot>,
) -> rusqlite::Result<Option<i64>> {
    let (made, before) = lib.edit_undoable(edit)?;
    *undo = Some(before);
    if let Edit::NotThis(faces, _) = edit {
        // They belong to someone: find out who now, not with the next scan.
        place_faces(lib, store, faces, levels)?;
    }
    Ok(made)
}
