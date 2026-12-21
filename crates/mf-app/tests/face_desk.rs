//! Photo searches, people and corrections. Needs the files from tools/fetch.sh.
use mf_app::face_desk::{FaceAnswer, FaceAsk, FaceDesk};
use mf_core::face_store::FaceStore;
use mf_core::grouping::Levels;
use mf_core::helper::{AiFiles, HelperCommand};
use mf_core::library::Library;
use mf_core::people::Edit;
use mf_core::worker::{Order, Step, Worker};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

const PASSWORD: &str = "test pass";

fn vendor() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor") }
fn face_photo(n: &str) -> PathBuf { vendor().join("test-faces").join(n) }
fn helper() -> HelperCommand {
    let (sys, file) = if cfg!(target_os = "macos") { ("mac", "libonnxruntime.dylib") }
        else if cfg!(windows) { ("windows", "onnxruntime.dll") }
        else if cfg!(target_arch = "aarch64") { ("linux-arm", "libonnxruntime.so") }
        else { ("linux-x64", "libonnxruntime.so") };
    let ai = AiFiles { runtime: vendor().join("runtime").join(sys).join(file), models: vendor().join("models") };
    HelperCommand::new(env!("CARGO_BIN_EXE_basira").into(), &ai, false)
}
struct Place { dir: tempfile::TempDir, db: PathBuf, store: Arc<FaceStore>, worker: Option<Worker> }
impl Place {
    /// A library in which these photos were already searched for faces.
    fn new(photos: &[&str]) -> Place {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Archive");
        std::fs::create_dir(&root).unwrap();
        for n in photos { std::fs::copy(face_photo(n), root.join(n)).unwrap(); }
        let db = dir.path().join("lib.db");
        let mut lib = Library::create(&db, PASSWORD).unwrap();
        lib.set_faces_on(true).unwrap();
        lib.add_root(&root, None).unwrap();
        let store: Arc<FaceStore> = Arc::default();
        let worker = Worker::start_with(db.clone(), PASSWORD.into(), store.clone(), Some(helper()));
        let start = Instant::now();
        while { let p = worker.progress(); p.scans == 0 || p.step != Step::Idle } {
            assert!(start.elapsed().as_secs() < 60);
            std::thread::sleep(Duration::from_millis(5));
        }
        Place { dir, db, store, worker: Some(worker) }
    }
    fn desk(&self) -> FaceDesk { FaceDesk::start(self.db.clone(), PASSWORD.into(), self.store.clone(), Some(helper()), Levels::DEFAULT) }
    fn lib(&self) -> Library { Library::open(&self.db, PASSWORD).unwrap() }
}
/// The first answer to question `id` that `pick` accepts.
fn answer<T>(desk: &FaceDesk, id: u64, pick: impl Fn(FaceAnswer) -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        for (n, a) in desk.answers() {
            if n == id { if let Some(t) = pick(a) { return t; } }
        }
        assert!(start.elapsed().as_secs() < 30, "no answer");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn found(desk: &FaceDesk, id: u64) -> mf_app::face_desk::PhotoResult {
    answer(desk, id, |a| match a { FaceAnswer::Found(r) => Some(r), FaceAnswer::Picture(_) => None, a => panic!("{a:?}") })
}

#[test]
fn photo_search_finds_the_same_person() {
    let place = Place::new(&["a1.jpg", "b1.jpg", "crew.jpg"]);
    let desk = place.desk();
    let id = desk.ask(FaceAsk::Photo(face_photo("a2.jpg")));
    let r = found(&desk, id);
    assert_eq!(r.files.iter().map(|f| f.file.name.as_str()).collect::<Vec<_>>(), ["a1.jpg"]);
    assert!(r.files[0].score > 0.6 && r.files[0].place[2] > 0.0 && r.place[2] > 0.0);
    // The picture itself follows, for the top of the page.
    let id = desk.ask(FaceAsk::Photo(face_photo("a2.jpg")));
    let jpeg = answer(&desk, id, |a| match a { FaceAnswer::Picture(p) => Some(p), _ => None });
    assert!(jpeg.starts_with(&[0xFF, 0xD8]));
}
#[test]
fn several_faces_ask_which() {
    let place = Place::new(&["a1.jpg", "crew.jpg"]);
    let desk = place.desk();
    let id = desk.ask(FaceAsk::Photo(face_photo("crew.jpg")));
    let places = answer(&desk, id, |a| match a { FaceAnswer::Faces(p) => Some(p), _ => None });
    assert_eq!(places.len(), 7);
    let id = desk.ask(FaceAsk::Look(2));
    let r = found(&desk, id);
    assert_eq!((r.files[0].file.name.as_str(), r.place), ("crew.jpg", places[2]));
    assert!(r.files[0].score > 0.9);
}
#[test]
fn no_face_and_unreadable_are_clear() {
    let place = Place::new(&["a1.jpg"]);
    let desk = place.desk();
    let blank = place.dir.path().join("blank.png");
    image::RgbImage::from_pixel(600, 400, image::Rgb([90, 90, 90])).save(&blank).unwrap();
    let id = desk.ask(FaceAsk::Photo(blank));
    answer(&desk, id, |a| matches!(a, FaceAnswer::NoFace).then_some(()));
    for name in ["text.jpg", "phone.heic"] {
        let p = place.dir.path().join(name);
        std::fs::write(&p, "not a picture the app knows").unwrap();
        let id = desk.ask(FaceAsk::Photo(p));
        answer(&desk, id, |a| matches!(a, FaceAnswer::CannotOpen).then_some(()));
    }
    let id = desk.ask(FaceAsk::Look(9));
    answer(&desk, id, |a| matches!(a, FaceAnswer::NoFace).then_some(()));
}
#[test]
fn it_says_when_faces_are_not_loaded_yet() {
    let place = Place::new(&["a1.jpg"]);
    let desk = FaceDesk::start(place.db.clone(), PASSWORD.into(), Arc::default(), Some(helper()), Levels::DEFAULT);
    let id = desk.ask(FaceAsk::Photo(face_photo("a2.jpg")));
    answer(&desk, id, |a| matches!(a, FaceAnswer::GettingReady).then_some(()));
}
#[test]
fn edits_are_never_dropped() {
    let place = Place::new(&["a1.jpg", "b1.jpg"]);
    let desk = place.desk();
    let person = place.lib().people(true).unwrap()[0].id;
    let mut ids = Vec::new();
    for i in 0..20 {
        ids.push(desk.ask(FaceAsk::Edit(Edit::Name(person, format!("name {i}")))));
        desk.ask(FaceAsk::People { everyone: true });
    }
    let start = Instant::now();
    let mut edited = Vec::new();
    while edited.len() < 20 {
        edited.extend(desk.answers().into_iter().filter(|(_, a)| matches!(a, FaceAnswer::Edited(_))).map(|(n, _)| n));
        assert!(start.elapsed().as_secs() < 10);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(edited, ids);
    assert!(place.lib().people(true).unwrap().iter().any(|p| p.id == person && p.name == "name 19"));
}
#[test]
fn a_person_page_lists_their_files() {
    let place = Place::new(&["a1.jpg", "a2.jpg", "b1.jpg"]);
    let desk = place.desk();
    let id = desk.ask(FaceAsk::People { everyone: true });
    let people = answer(&desk, id, |a| match a { FaceAnswer::People(p) => Some(p), _ => None });
    assert_eq!(people.iter().map(|p| p.photos).collect::<Vec<_>>(), [2, 1]);
    let id = desk.ask(FaceAsk::Person(people[0].id));
    let page = answer(&desk, id, |a| match a { FaceAnswer::Person(p) => Some(p), _ => None });
    assert_eq!(page.files.len(), 2);
    assert!(page.files.iter().all(|f| f.faces.len() == 1 && f.place[2] > 0.0));
    // "Not this person" finds the face another place at once, not only with the next scan.
    let id = desk.ask(FaceAsk::Edit(Edit::NotThis(page.files[0].faces.clone(), people[0].id)));
    answer(&desk, id, |a| matches!(a, FaceAnswer::Edited(_)).then_some(()));
    assert_eq!(place.lib().unplaced_faces().unwrap(), 0);
    assert_eq!(place.lib().people(true).unwrap().len(), 3);
    let id = desk.ask(FaceAsk::Person(99_999));
    answer(&desk, id, |a| matches!(a, FaceAnswer::NoSuchPerson).then_some(()));
}
#[test]
fn rename_during_a_scan_takes_effect() {
    let mut place = Place::new(&["a1.jpg", "b1.jpg"]);
    let person = place.lib().people(true).unwrap()[0].id;
    let more = place.dir.path().join("Archive/more");
    std::fs::create_dir(&more).unwrap();
    for i in 0..30 { std::fs::copy(face_photo("a2.jpg"), more.join(format!("{i}.jpg"))).unwrap(); }
    let w = place.worker.take().unwrap();
    let before = w.progress().scans;
    w.send(Order::Rescan);
    let start = Instant::now();
    while w.progress().step != Step::Faces { assert!(start.elapsed().as_secs() < 60); std::thread::sleep(Duration::from_millis(2)); }
    let desk = place.desk();
    let start = Instant::now();
    let id = desk.ask(FaceAsk::Edit(Edit::Name(person, "Khaled".into())));
    answer(&desk, id, |a| matches!(a, FaceAnswer::Edited(_)).then_some(()));
    assert!(start.elapsed() < Duration::from_secs(1), "{:?}", start.elapsed());
    let start = Instant::now();
    while w.progress().scans == before { assert!(start.elapsed().as_secs() < 60); std::thread::sleep(Duration::from_millis(5)); }
    assert!(place.lib().people(true).unwrap().iter().any(|p| p.id == person && p.name == "Khaled"));
}
#[test]
fn searched_photo_is_not_kept() {
    let place = Place::new(&["a1.jpg"]);
    let before = (place.lib().count().unwrap(), place.lib().face_counts().unwrap(), place.store.len());
    let desk = place.desk();
    let id = desk.ask(FaceAsk::Photo(face_photo("b1.jpg")));
    assert!(found(&desk, id).files.is_empty());
    assert_eq!((place.lib().count().unwrap(), place.lib().face_counts().unwrap(), place.store.len()), before);
}
#[test]
fn closing_waits_for_corrections() {
    let place = Place::new(&["a1.jpg"]);
    let desk = place.desk();
    let person = place.lib().people(true).unwrap()[0].id;
    for i in 0..30 { desk.ask(FaceAsk::Edit(Edit::Name(person, format!("name {i}")))); }
    assert!(desk.settle(Duration::from_secs(10)));
    assert_eq!(place.lib().people(true).unwrap()[0].name, "name 29");
}
#[test]
fn undo_restores_not_this_person() {
    let place = Place::new(&["a1.jpg", "a2.jpg", "b1.jpg"]);
    let desk = place.desk();
    let state = || { let lib = place.lib(); let people = lib.people(true).unwrap(); let faces: Vec<_> = people.iter().map(|p| lib.faces_of_person(p.id).unwrap()).collect(); (people, faces) };
    let before = state();
    let a = before.0[0].id;
    let id = desk.ask(FaceAsk::Edit(Edit::NotThis(vec![before.1[0][0].id], a)));
    answer(&desk, id, |x| matches!(x, FaceAnswer::Edited(_)).then_some(()));
    assert_ne!(state(), before);
    let id = desk.ask(FaceAsk::Undo);
    answer(&desk, id, |x| matches!(x, FaceAnswer::Undone).then_some(()));
    assert_eq!(state(), before);
    // Only once.
    let id = desk.ask(FaceAsk::Undo);
    answer(&desk, id, |x| matches!(x, FaceAnswer::NothingToUndo).then_some(()));
}
#[test]
fn same_name_asks_first() {
    let place = Place::new(&["a1.jpg", "b1.jpg"]);
    let desk = place.desk();
    let people = place.lib().people(true).unwrap();
    let (a, b) = (people[0].id, people[1].id);
    let id = desk.ask(FaceAsk::Name(a, "أحمد".into()));
    answer(&desk, id, |x| matches!(x, FaceAnswer::Edited(_)).then_some(()));
    let id = desk.ask(FaceAsk::Name(b, "احمد".into()));
    let other = answer(&desk, id, |x| match x { FaceAnswer::SameName { other, .. } => Some(other), _ => None });
    assert_eq!(other.id, a);
    assert_eq!(place.lib().people(true).unwrap().iter().find(|p| p.id == b).unwrap().name, "", "nothing is changed before the answer");
}
#[test]
fn report_is_saved_where_asked() {
    let place = Place::new(&["a1.jpg"]);
    let desk = place.desk();
    let d = tempfile::tempdir().unwrap();
    let id = desk.ask(FaceAsk::Report(d.path().join("report.txt")));
    answer(&desk, id, |x| matches!(x, FaceAnswer::Reported).then_some(()));
    let text = std::fs::read_to_string(d.path().join("report.txt")).unwrap();
    assert!(text.contains("Numbers only") && !text.contains("a1"), "{text}");
    let id = desk.ask(FaceAsk::Report(d.path().join("no folder/report.txt")));
    answer(&desk, id, |x| matches!(x, FaceAnswer::Failed(_)).then_some(()));
}
#[test]
fn forgetting_leaves_nothing_to_undo_or_look_for() {
    let place = Place::new(&["a1.jpg"]);
    let desk = place.desk();
    let id = desk.ask(FaceAsk::Photo(face_photo("a2.jpg")));
    found(&desk, id);
    let person = place.lib().people(true).unwrap()[0].id;
    desk.ask(FaceAsk::Edit(Edit::Name(person, "Khaled".into())));
    desk.ask(FaceAsk::Forget);
    let id = desk.ask(FaceAsk::Undo);
    answer(&desk, id, |x| matches!(x, FaceAnswer::NothingToUndo).then_some(()));
    let id = desk.ask(FaceAsk::Look(0));
    answer(&desk, id, |x| matches!(x, FaceAnswer::NoFace).then_some(()));
}
