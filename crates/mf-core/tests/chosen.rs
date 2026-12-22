//! From "this person", "this event" and so on to a list of files.
use mf_core::chosen::{resolve, What};
use mf_core::engine::Face;
use mf_core::helper::FoundFace;
use mf_core::library::{DateSource, Entry, Kind, KindFilter, Library, State};
use mf_core::people::Edit;
use mf_core::rows::library_rows;
use std::path::Path;

const PASSWORD: &str = "pass word";

fn entry(rel: &str, taken_at: i64) -> Entry {
    Entry { root: 1, rel: rel.into(), kind: Kind::Photo, size: 10, modified: 1, taken_at, date_source: DateSource::Inside, cloud_only: false, text: String::new() }
}
fn library(dir: &Path, rels: &[&str]) -> (Library, Vec<i64>) {
    let mut lib = Library::create(&dir.join("lib.db"), PASSWORD).unwrap();
    lib.add_root(dir, None).unwrap();
    let keys = lib.upsert(&rels.iter().enumerate().map(|(i, r)| entry(r, 1_000_000 + i as i64)).collect::<Vec<_>>()).unwrap();
    (lib, keys)
}
fn names(c: &mf_core::chosen::Chosen) -> Vec<String> {
    c.files.iter().map(|f| f.rel.clone()).collect()
}
fn face(seed: i8) -> FoundFace {
    FoundFace {
        face: Face { x: 0.1, y: 0.2, w: 0.3, h: 0.4, points: [[0.0; 2]; 5], score: 0.9 },
        print: std::array::from_fn(|i| seed.wrapping_mul(7).wrapping_add(i as i8)),
    }
}

#[test]
fn folder_takes_subfolders_but_not_neighbours() {
    let d = tempfile::tempdir().unwrap();
    let (lib, _) = library(d.path(), &["Course/a.jpg", "Course/Day 1/a.jpg", "Course 2/b.jpg", "Course0/c.jpg", "Coursework.jpg", "top.jpg"]);
    let c = resolve(&lib, &What::Folder { root: 1, rel: "Course".into() }).unwrap();
    assert_eq!(names(&c), ["Course/Day 1/a.jpg", "Course/a.jpg"], "newest first");
    assert_eq!(c.title, "Course");
    assert_eq!(c.bytes, 20);
    let all = resolve(&lib, &What::Folder { root: 1, rel: String::new() }).unwrap();
    assert_eq!(all.files.len(), 6, "the whole added folder");
}

#[test]
fn folder_name_with_percent_and_underscore() {
    let d = tempfile::tempdir().unwrap();
    let (lib, _) = library(d.path(), &["100%_done/a.jpg", "100x-done/b.jpg", "100%_done/x/c.jpg"]);
    let c = resolve(&lib, &What::Folder { root: 1, rel: "100%_done".into() }).unwrap();
    assert_eq!(names(&c), ["100%_done/x/c.jpg", "100%_done/a.jpg"]);
}

#[test]
fn person_gives_each_file_once() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), &["one.jpg", "two.jpg"]);
    let mut faces = lib.put_faces(keys[0], None, &[face(1), face(2)]).unwrap();
    faces.extend(lib.put_faces(keys[1], None, &[face(3)]).unwrap());
    let person = lib.edit(&Edit::NewPerson(faces)).unwrap().unwrap();
    lib.edit(&Edit::Name(person, "Khaled".into())).unwrap();
    let c = resolve(&lib, &What::Person(person)).unwrap();
    assert_eq!(names(&c), ["two.jpg", "one.jpg"]);
    assert_eq!(c.title, "Khaled");
    lib.edit(&Edit::Name(person, String::new())).unwrap();
    assert_eq!(resolve(&lib, &What::Person(person)).unwrap().title, "", "unnamed");
}

#[test]
fn search_is_not_cut_at_the_screen_limit() {
    let d = tempfile::tempdir().unwrap();
    let rels: Vec<String> = (0..5_000).map(|i| format!("trip {i:04}.jpg")).collect();
    let (lib, _) = library(d.path(), &rels.iter().map(String::as_str).collect::<Vec<_>>());
    let c = resolve(&lib, &What::Search { text: "trip".into(), kind: KindFilter::All }).unwrap();
    assert_eq!(c.files.len(), 5_000);
    assert_eq!(c.title, "");
}

#[test]
fn away_and_cloud_files_are_counted_not_given() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), &["a.jpg", "b.jpg", "c.jpg"]);
    lib.set_state(keys[1], State::CloudOnly).unwrap();
    let c = resolve(&lib, &What::Files(vec![keys[0], keys[1], keys[2], keys[0]])).unwrap();
    assert_eq!((names(&c), c.away, c.cloud), (vec!["c.jpg".to_string(), "a.jpg".into()], 0, 1), "each once");
    lib.set_root_online(1, false, d.path()).unwrap();
    let c = resolve(&lib, &What::Files(keys.clone())).unwrap();
    assert_eq!((c.files.len(), c.away, c.cloud, c.bytes), (0, 3, 0, 0));
}

#[test]
fn event_gives_its_row() {
    let d = tempfile::tempdir().unwrap();
    let (lib, _) = library(d.path(), &["Trip/a.jpg", "Trip/b.jpg", "Home/c.jpg"]);
    let row = library_rows(&lib, 0, 10).unwrap().into_iter().find(|r| r.folder == "Trip").unwrap();
    let c = resolve(&lib, &What::Event(row)).unwrap();
    assert_eq!((names(&c), c.title.as_str()), (vec!["Trip/b.jpg".to_string(), "Trip/a.jpg".into()], "Trip"));
}
