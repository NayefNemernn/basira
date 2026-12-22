//! Faces found by the background scan. Needs the files from tools/fetch.sh.
use mf_core::face_store::FaceStore;
use mf_core::helper::{AiFiles, HelperCommand};
use mf_core::library::Library;
use mf_core::people::{Edit, Person};
use mf_core::worker::{Order, Progress, Step, Worker};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const PASSWORD: &str = "test pass";

fn vendor() -> PathBuf { Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor") }
fn helper(extra: &[&str]) -> HelperCommand {
    let (sys, file) = if cfg!(target_os = "macos") { ("mac", "libonnxruntime.dylib") }
        else if cfg!(windows) { ("windows", "onnxruntime.dll") }
        else if cfg!(target_arch = "aarch64") { ("linux-arm", "libonnxruntime.so") }
        else { ("linux-x64", "libonnxruntime.so") };
    let ai = AiFiles { runtime: vendor().join("runtime").join(sys).join(file), models: vendor().join("models") };
    let mut c = HelperCommand::new(env!("CARGO_BIN_EXE_mf-helper").into(), &ai, false); // normal priority only makes the tests quicker
    c.args.extend(extra.iter().map(Into::into));
    c
}
struct Place { _dir: TempDir, root: PathBuf, db: PathBuf, store: Arc<FaceStore> }
impl Place {
    /// A folder "2003" with the three portraits, and a library with it added.
    fn new(faces_on: bool) -> Place {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Archive");
        std::fs::create_dir_all(root.join("2003")).unwrap();
        for n in ["a1.jpg", "a2.jpg", "b1.jpg"] { std::fs::copy(vendor().join("test-faces").join(n), root.join("2003").join(n)).unwrap(); }
        let db = dir.path().join("lib.db");
        let mut lib = Library::create(&db, PASSWORD).unwrap();
        lib.set_faces_on(faces_on).unwrap();
        lib.add_root(&root, None).unwrap();
        Place { _dir: dir, root, db, store: Arc::default() }
    }
    fn start_with(&self, extra: &[&str]) -> Worker {
        Worker::start_with(self.db.clone(), PASSWORD.into(), self.store.clone(), Some(helper(extra)))
    }
    fn start(&self) -> Worker { self.start_with(&[]) }
    fn lib(&self) -> Library { Library::open(&self.db, PASSWORD).unwrap() }
    fn person_in(&self, name: &str) -> Option<Person> {
        let lib = self.lib();
        let file = lib.search(name, mf_core::library::KindFilter::All, 10).unwrap().into_iter().find(|f| f.name == name)?;
        let id = lib.faces_of(file.key).unwrap().first()?.person?;
        lib.people(true).unwrap().into_iter().find(|p| p.id == id)
    }
}
fn wait_for(w: &Worker, what: &str, done: impl Fn(&Progress) -> bool) -> Progress {
    let start = Instant::now();
    loop {
        let p = w.progress();
        if done(&p) { return p; }
        assert!(start.elapsed() < Duration::from_secs(60), "timed out waiting for {what}: {p:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
fn faces_done(n: u64) -> impl Fn(&Progress) -> bool { move |p| p.step == Step::Idle && p.scans > 0 && p.faces_done >= n }
/// A new scan from now until its end.
fn rescan(w: &Worker) -> Progress {
    let before = wait_for(w, "rest", |p| p.step == Step::Idle).scans;
    w.send(Order::Rescan);
    wait_for(w, "the next scan", |p| p.step == Step::Idle && p.scans > before)
}

#[test]
fn scan_finds_and_groups_faces() {
    let place = Place::new(true);
    let w = place.start();
    let p = wait_for(&w, "faces", faces_done(3));
    assert_eq!((p.faces_total, p.faces_found, p.faces_fault), (3, 3, None));
    let (a1, a2, b1) = (place.person_in("a1.jpg").unwrap(), place.person_in("a2.jpg").unwrap(), place.person_in("b1.jpg").unwrap());
    assert_eq!(a1.id, a2.id);
    assert_ne!(a1.id, b1.id);
    assert_eq!((a1.photos, place.store.len()), (2, 3));
}
#[test]
fn previews_come_before_faces() {
    let place = Place::new(true);
    let w = place.start();
    let p = wait_for(&w, "the faces step", |p| p.step == Step::Faces);
    assert_eq!((p.previewed, p.total_photos), (3, 3));
    assert!(place.lib().needs_preview(10).unwrap().is_empty());
}
#[test]
fn faces_wait_for_the_users_yes() {
    let place = Place::new(false);
    let w = place.start();
    wait_for(&w, "previews", |p| p.step == Step::Idle && p.scans > 0);
    assert_eq!(place.lib().face_counts().unwrap().0, 0);
    w.send(Order::Faces(true));
    wait_for(&w, "faces", faces_done(3));
    assert_eq!(place.lib().face_counts().unwrap(), (3, 3, 3));
}
#[test]
fn a_known_person_gets_a_picture() {
    let place = Place::new(true);
    let w = place.start();
    wait_for(&w, "faces", faces_done(3));
    let a = place.person_in("a1.jpg").unwrap();
    assert!(!a.has_picture, "only people on the People page get one");
    place.lib().edit(&Edit::Name(a.id, "Eileen".into())).unwrap();
    w.send(Order::People);
    let start = Instant::now();
    while !place.person_in("a1.jpg").unwrap().has_picture { assert!(start.elapsed().as_secs() < 30); std::thread::sleep(Duration::from_millis(20)); }
    let picture = image::load_from_memory(&place.lib().person_picture(a.id).unwrap().unwrap()).unwrap();
    assert_eq!((picture.width(), picture.height()), (360, 480));
}
#[test]
fn renamed_folder_keeps_names() {
    let place = Place::new(true);
    let w = place.start();
    wait_for(&w, "faces", faces_done(3));
    let a = place.person_in("a1.jpg").unwrap().id;
    place.lib().edit(&Edit::Name(a, "Eileen".into())).unwrap();
    std::fs::rename(place.root.join("2003"), place.root.join("Crew 2003")).unwrap();
    let p = rescan(&w);
    assert_eq!(p.faces_looked, 0, "no photo needs the AI again");
    assert_eq!(place.lib().count().unwrap(), 3);
    for n in ["a1.jpg", "a2.jpg"] {
        let p = place.person_in(n).unwrap();
        assert_eq!((p.id, p.name.as_str()), (a, "Eileen"));
    }
    assert!(place.lib().needs_preview(10).unwrap().is_empty());
}
#[test]
fn file_moved_between_added_folders_keeps_names() {
    let place = Place::new(true);
    let other = place.root.with_file_name("Other");
    std::fs::create_dir(&other).unwrap();
    place.lib().add_root(&other, None).unwrap();
    let w = place.start();
    wait_for(&w, "faces", faces_done(3));
    let b = place.person_in("b1.jpg").unwrap().id;
    place.lib().edit(&Edit::Name(b, "Peggy".into())).unwrap();
    std::fs::rename(place.root.join("2003/b1.jpg"), other.join("moved.jpg")).unwrap();
    rescan(&w);
    assert_eq!(place.person_in("moved.jpg").unwrap().id, b);
    assert_eq!(place.lib().count().unwrap(), 3);
}
#[test]
fn a_new_file_time_alone_changes_nothing() {
    let place = Place::new(true);
    let w = place.start();
    wait_for(&w, "faces", faces_done(3));
    let a = place.person_in("a1.jpg").unwrap().id;
    place.lib().edit(&Edit::Name(a, "Eileen".into())).unwrap();
    // As when a drive's clock rule changes by an hour in spring.
    let file = std::fs::File::options().write(true).open(place.root.join("2003/a1.jpg")).unwrap();
    file.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600)).unwrap();
    let p = rescan(&w);
    assert_eq!(p.faces_looked, 0);
    assert_eq!(place.person_in("a1.jpg").unwrap().name, "Eileen");
    assert!(place.lib().needs_faces(10).unwrap().is_empty());
}
#[test]
fn deleted_photo_is_still_removed() {
    let place = Place::new(true);
    let w = place.start();
    wait_for(&w, "faces", faces_done(3));
    std::fs::remove_file(place.root.join("2003/b1.jpg")).unwrap();
    rescan(&w);
    let lib = place.lib();
    assert_eq!((lib.count().unwrap(), lib.people(true).unwrap().len()), (2, 1));
}
#[test]
fn away_drive_does_not_mark_faces() {
    let place = Place::new(false);
    let w = place.start();
    wait_for(&w, "previews", |p| p.step == Step::Idle && p.scans > 0);
    w.send(Order::Pause);
    w.send(Order::Faces(true));
    std::fs::rename(&place.root, place.root.with_file_name("away")).unwrap();
    w.send(Order::Resume);
    rescan(&w);
    std::fs::rename(place.root.with_file_name("away"), &place.root).unwrap();
    rescan(&w);
    assert_eq!(place.lib().face_counts().unwrap(), (3, 3, 3));
}
#[test]
fn a_photo_that_stops_the_ai_is_skipped() {
    let place = Place::new(true);
    std::fs::copy(vendor().join("test-faces/a1.jpg"), place.root.join("bad.jpg")).unwrap();
    let w = place.start_with(&["--crash-faces", "bad.jpg"]);
    let p = wait_for(&w, "faces", faces_done(4));
    assert_eq!((p.faces_found, p.failed, p.faces_fault), (3, 0, None));
    assert!(place.lib().needs_preview(10).unwrap().is_empty(), "its preview is kept");
}
#[test]
fn a_broken_helper_marks_no_photo() {
    let place = Place::new(true);
    for i in 0..10 { std::fs::copy(vendor().join("test-faces/a1.jpg"), place.root.join(format!("{i}.jpg"))).unwrap(); }
    // Starts and ends at once, as when a security program stops it.
    let broken = HelperCommand { program: env!("CARGO_BIN_EXE_mf-helper").into(), args: vec!["nonsense".into()] };
    let w = Worker::start_with(place.db.clone(), PASSWORD.into(), place.store.clone(), Some(broken));
    let p = wait_for(&w, "the end", |p| p.step == Step::Idle && p.scans > 0);
    assert!(p.faces_fault.is_some());
    assert_eq!((p.previewed, p.failed), (13, 0), "previews are made without it");
    assert_eq!(place.lib().needs_faces(100).unwrap().len(), 13);
    drop(w);
    let w = place.start();
    wait_for(&w, "faces", faces_done(13));
}
#[test]
fn deleting_face_data_is_quick_and_final() {
    let place = Place::new(true);
    for i in 0..30 { std::fs::copy(vendor().join("test-faces/a2.jpg"), place.root.join(format!("{i}.jpg"))).unwrap(); }
    let w = place.start();
    wait_for(&w, "some faces", |p| p.step == Step::Faces && p.faces_done > 0);
    w.send(Order::DeleteFaces);
    let p = wait_for(&w, "the deletion", |p| p.step == Step::Idle && p.faces_deleted == 1);
    assert_eq!((p.faces_on, p.faces_total, p.faces_found), (false, 0, 0));
    assert!(p.faces_done < 33, "it did not wait for the whole step");
    rescan(&w);
    let lib = place.lib();
    assert_eq!(lib.face_counts().unwrap().0, 0);
    assert!(!lib.faces_on().unwrap() && lib.people(true).unwrap().is_empty() && place.store.is_empty());
}
#[test]
fn stop_during_faces_is_quick() {
    let place = Place::new(true);
    for i in 0..30 { std::fs::copy(vendor().join("test-faces/a2.jpg"), place.root.join(format!("{i}.jpg"))).unwrap(); }
    let w = place.start();
    wait_for(&w, "some faces", |p| p.step == Step::Faces && p.faces_done > 0);
    let start = Instant::now();
    drop(w);
    assert!(start.elapsed() < Duration::from_millis(50), "{:?}", start.elapsed());
    std::thread::sleep(Duration::from_millis(1500));
    let done = place.lib().face_counts().unwrap().0;
    assert!(done > 0 && done < 33);
    // The next opening goes on from there, with the earlier faces in memory.
    let w = Worker::start_with(place.db.clone(), PASSWORD.into(), Arc::default(), Some(helper(&[])));
    wait_for(&w, "the rest", faces_done(33));
    assert!(w.progress().faces_looked <= 33 - done);
    assert_eq!(place.lib().unplaced_faces().unwrap(), 0);
}
#[test]
fn turning_faces_off_keeps_what_is_known() {
    let place = Place::new(true);
    let w = place.start();
    wait_for(&w, "faces", faces_done(3));
    w.send(Order::Faces(false));
    wait_for(&w, "the end", |p| p.step == Step::Idle && !p.faces_on && p.scans > 1);
    std::fs::copy(vendor().join("test-faces/a1.jpg"), place.root.join("new.jpg")).unwrap();
    let p = rescan(&w);
    assert_eq!((p.faces_looked, p.faces_found, place.lib().people(true).unwrap().len()), (0, 3, 2));
    w.send(Order::Faces(true));
    wait_for(&w, "the new one", faces_done(4));
}
#[test]
fn failed_photos_are_counted() {
    let place = Place::new(true);
    std::fs::copy(vendor().join("test-faces/a1.jpg"), place.root.join("bad.jpg")).unwrap();
    let w = place.start_with(&["--crash-faces", "bad.jpg"]);
    assert_eq!(wait_for(&w, "faces", faces_done(4)).faces_failed, 1);
    assert_eq!(rescan(&w).faces_failed, 1);
}
#[test]
fn a_new_matcher_prints_again_and_keeps_names() {
    let place = Place::new(true);
    {
        let w = place.start();
        wait_for(&w, "faces", faces_done(3));
    }
    let a = place.person_in("a1.jpg").unwrap();
    let mut lib = place.lib();
    lib.edit(&Edit::Name(a.id, "Eileen".into())).unwrap();
    let ids: Vec<i64> = lib.faces_of_person(a.id).unwrap().iter().map(|f| f.id).collect();
    lib.edit(&Edit::Same(ids.clone(), a.id)).unwrap();
    // As if the faces had been found by an older matcher.
    lib.start_matcher(-1).unwrap();
    drop(lib);
    let store = Arc::new(FaceStore::default());
    let w = Worker::start_with(place.db.clone(), PASSWORD.into(), store.clone(), Some(helper(&[])));
    wait_for(&w, "new prints", |p| p.step == Step::Idle && p.scans > 0 && p.faces_done >= 3);
    let lib = place.lib();
    let again: Vec<i64> = lib.faces_of_person(a.id).unwrap().iter().map(|f| f.id).collect();
    assert_eq!(again, ids, "the same faces keep their person");
    assert_eq!(lib.person(a.id).unwrap().unwrap().name, "Eileen");
    assert_ne!(place.person_in("b1.jpg").unwrap().id, a.id);
    assert_eq!(store.len(), 3);
    assert!(lib.needs_faces(10).unwrap().is_empty());
}
