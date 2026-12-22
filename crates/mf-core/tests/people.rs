//! Faces and people in the encrypted library.
use mf_core::engine::Face;
use mf_core::helper::FoundFace;
use mf_core::library::{DateSource, Entry, Kind, Library, OpenError, State};
use mf_core::people::Edit;
use std::path::Path;

const PASSWORD: &str = "pass word";

fn entry(rel: &str, taken_at: i64) -> Entry {
    Entry { root: 1, rel: rel.into(), kind: Kind::Photo, size: 10, modified: 1, taken_at, date_source: DateSource::Inside, cloud_only: false, text: String::new() }
}
/// A library with `n` photos, 0 the oldest, and faces on. Returns the photos' keys.
fn library(dir: &Path, n: i64) -> (Library, Vec<i64>) {
    let mut lib = Library::create(&dir.join("lib.db"), PASSWORD).unwrap();
    lib.add_root(dir, None).unwrap();
    let keys = lib.upsert(&(0..n).map(|i| entry(&format!("p{i:03}.jpg"), 1_000_000 + i)).collect::<Vec<_>>()).unwrap();
    lib.set_faces_on(true).unwrap();
    (lib, keys)
}
fn face(seed: i8) -> FoundFace {
    FoundFace {
        face: Face { x: 0.1, y: 0.2, w: 0.3, h: 0.4, points: [[0.0; 2]; 5], score: 0.9 },
        print: std::array::from_fn(|i| seed.wrapping_mul(7).wrapping_add(i as i8)),
    }
}
/// One face in each photo; returns the face ids.
fn one_each(lib: &mut Library, keys: &[i64]) -> Vec<i64> {
    keys.iter().enumerate().map(|(i, k)| lib.put_faces(*k, None, &[face(i as i8)]).unwrap()[0]).collect()
}
fn new_person(lib: &mut Library, faces: &[i64]) -> i64 { lib.edit(&Edit::NewPerson(faces.to_vec())).unwrap().unwrap() }
fn asked(lib: &Library) -> Vec<i64> { lib.needs_faces(100).unwrap().iter().map(|f| f.key).collect() }

#[test]
fn faces_are_saved_with_their_photo() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    assert_eq!(asked(&lib), [keys[1], keys[0]], "newest first");
    let ids = lib.put_faces(keys[0], Some(77), &[face(1), face(2)]).unwrap();
    let got = lib.faces_of(keys[0]).unwrap();
    assert_eq!(got.iter().map(|f| f.id).collect::<Vec<_>>(), ids);
    assert_eq!((got[0].place, got[0].person, got[0].sure, got[0].file), ([0.1, 0.2, 0.3, 0.4], None, false, keys[0]));
    assert_eq!(asked(&lib), [keys[1]]);
    assert_eq!(lib.face_counts().unwrap(), (1, 2, 2));
}
#[test]
fn a_photo_without_faces_is_not_asked_again() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    lib.put_faces(keys[0], None, &[]).unwrap();
    lib.fail_faces(keys[1], "damaged").unwrap();
    assert!(asked(&lib).is_empty());
    assert_eq!(lib.face_counts().unwrap(), (2, 2, 0));
}
#[test]
fn edited_photo_is_looked_at_again() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    one_each(&mut lib, &keys);
    lib.upsert(&[Entry { size: 11, ..entry("p000.jpg", 1_000_000) }]).unwrap();
    assert!(lib.faces_of(keys[0]).unwrap().is_empty());
    assert_eq!(asked(&lib), keys);
}
#[test]
fn removed_file_takes_its_faces() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    let f = one_each(&mut lib, &keys);
    let named = new_person(&mut lib, &f[..1]);
    lib.edit(&Edit::Name(named, "خالد".into())).unwrap();
    new_person(&mut lib, &f[1..]);
    assert_eq!(lib.people(true).unwrap().len(), 2);
    lib.remove_keys(&keys).unwrap();
    let left = lib.people(true).unwrap();
    assert_eq!(left.iter().map(|p| (p.name.as_str(), p.photos)).collect::<Vec<_>>(), [("خالد", 0)]);
    assert_eq!(lib.face_counts().unwrap(), (0, 0, 0));
}
#[test]
fn merge_keeps_name_and_corrections() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 6);
    let f = one_each(&mut lib, &keys);
    let (a, b, c) = (new_person(&mut lib, &f[0..2]), new_person(&mut lib, &f[2..4]), new_person(&mut lib, &f[4..5]));
    lib.edit(&Edit::Name(b, "Sara".into())).unwrap();
    // Face 5 was once said not to be b. After the merge it is not a either.
    lib.edit(&Edit::NotThis(vec![f[5]], b)).unwrap();
    lib.edit(&Edit::Merge { keep: a, others: vec![b, c] }).unwrap();
    let people = lib.people(true).unwrap();
    assert_eq!(people.iter().map(|p| (p.id, p.name.as_str(), p.photos)).collect::<Vec<_>>(), [(a, "Sara", 5)]);
    assert!(keys[..5].iter().all(|k| lib.faces_of(*k).unwrap()[0].sure));
    assert_eq!(lib.rejected(f[5]).unwrap(), [a]);
}
#[test]
fn not_this_can_be_taken_back() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    let f = one_each(&mut lib, &keys);
    let p = new_person(&mut lib, &f);
    lib.edit(&Edit::NotThis(vec![f[0]], p)).unwrap();
    assert_eq!((lib.faces_of(keys[0]).unwrap()[0].person, lib.rejected(f[0]).unwrap()), (None, vec![p]));
    lib.edit(&Edit::Same(vec![f[0]], p)).unwrap();
    let now = &lib.faces_of(keys[0]).unwrap()[0];
    assert_eq!((now.person, now.sure, lib.rejected(f[0]).unwrap()), (Some(p), true, vec![]));
}
#[test]
fn split_makes_a_new_person() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 8);
    let f = one_each(&mut lib, &keys);
    let p = new_person(&mut lib, &f);
    let q = new_person(&mut lib, &f[..3]);
    let photos = |id| lib.people(true).unwrap().iter().find(|x| x.id == id).unwrap().photos;
    assert_eq!((photos(p), photos(q)), (5, 3));
    // The user separated them, so the three are never put back with the first person.
    assert_eq!(lib.rejected(f[0]).unwrap(), [p]);
}
#[test]
fn person_files_are_listed_once() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    let twice = lib.put_faces(keys[0], None, &[face(1), face(2)]).unwrap();
    let once = lib.put_faces(keys[1], None, &[face(3)]).unwrap();
    let p = new_person(&mut lib, &[twice, once].concat());
    assert_eq!(lib.person_files(p).unwrap().iter().map(|f| f.key).collect::<Vec<_>>(), [keys[1], keys[0]]);
    assert_eq!(lib.people(true).unwrap()[0].photos, 2);
}
#[test]
fn the_people_page_shows_named_and_frequent_people() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 10);
    let f = one_each(&mut lib, &keys);
    let often = new_person(&mut lib, &f[0..5]);
    let some = new_person(&mut lib, &f[5..8]);
    let named = new_person(&mut lib, &f[8..9]);
    let once = new_person(&mut lib, &f[9..10]);
    lib.edit(&Edit::Name(named, "  Omar  ".into())).unwrap();
    let ids = |all| lib.people(all).unwrap().iter().map(|p| p.id).collect::<Vec<_>>();
    assert_eq!(ids(false), [named, often, some]);
    assert_eq!(ids(true), [named, often, some, once]);
    assert_eq!(lib.people(false).unwrap()[0].name, "Omar");
}
#[test]
fn delete_all_leaves_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 50);
    let f = one_each(&mut lib, &keys);
    let p = new_person(&mut lib, &f);
    lib.edit(&Edit::Name(p, "Secret Name".into())).unwrap();
    lib.edit(&Edit::NotThis(vec![f[0]], p)).unwrap();
    lib.delete_all_faces().unwrap();
    assert!(!lib.faces_on().unwrap());
    assert!(lib.people(true).unwrap().is_empty() && lib.faces_of(keys[1]).unwrap().is_empty() && lib.rejected(f[0]).unwrap().is_empty());
    assert_eq!(lib.count().unwrap(), 50, "the files stay");
    assert_eq!(std::fs::metadata(d.path().join("lib.db-wal")).map_or(0, |m| m.len()), 0, "nothing left in the log file");
    drop(lib);
    // Decrypt every page and look for what was deleted.
    let plain = d.path().join("plain.db");
    let db = rusqlite::Connection::open(d.path().join("lib.db")).unwrap();
    db.pragma_update(None, "key", PASSWORD).unwrap();
    db.execute("ATTACH DATABASE ? AS plain KEY ''", [plain.to_str().unwrap()]).unwrap();
    db.query_row("SELECT sqlcipher_export('plain')", [], |_| Ok(())).unwrap();
    let bytes = std::fs::read(plain).unwrap();
    let has = |what: &[u8]| bytes.windows(what.len()).any(|w| w == what);
    let print: Vec<u8> = face(5).print.iter().map(|x| *x as u8).collect();
    assert!(!has(&print) && !has(b"Secret Name"));
}
#[test]
fn offline_and_failed_files_are_not_asked_for() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 3);
    lib.set_state(keys[0], State::Failed).unwrap();
    lib.set_state(keys[1], State::CloudOnly).unwrap();
    assert_eq!(asked(&lib), [keys[2]]);
    lib.set_root_online(1, false, d.path()).unwrap();
    assert!(asked(&lib).is_empty());
}
#[test]
fn old_library_is_upgraded() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.db");
    let (lib, _) = library(d.path(), 3);
    drop(lib);
    // Back to how version 1 left it: no face tables, no number, and a RAW file it could not read.
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "key", PASSWORD).unwrap();
    db.execute_batch("DROP TABLE faces; DROP TABLE face_checks; DROP TABLE people; DROP TABLE not_person; DROP TABLE face_cells; DROP TABLE facts;
        UPDATE files SET state = 2, name = 'x.CR2' WHERE key = 1; PRAGMA user_version = 0;").unwrap();
    drop(db);
    let mut lib = Library::open(&path, PASSWORD).unwrap();
    assert_eq!(lib.count().unwrap(), 3);
    assert!(!lib.faces_on().unwrap(), "off until the user agrees");
    assert_eq!(lib.get(1).unwrap().unwrap().state, State::Ok);
    lib.put_faces(1, None, &[face(1)]).unwrap();
    // Only once: a second opening does not try the RAW file again.
    lib.set_state(1, State::Failed).unwrap();
    drop(lib);
    assert_eq!(Library::open(&path, PASSWORD).unwrap().get(1).unwrap().unwrap().state, State::Failed);
}
#[test]
fn newer_library_is_refused() {
    let d = tempfile::tempdir().unwrap();
    let path = d.path().join("lib.db");
    drop(library(d.path(), 1));
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "key", PASSWORD).unwrap();
    db.execute_batch("PRAGMA user_version = 99; PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
    drop(db);
    let before = std::fs::read(&path).unwrap();
    let Err(e) = Library::open(&path, PASSWORD) else { panic!() };
    assert!(matches!(e, OpenError::Newer));
    assert!(e.to_string().contains("newer version of Basira"));
    assert!(before == std::fs::read(&path).unwrap(), "unchanged");
}

/// Everything about people, to compare before and after.
fn everything(lib: &Library, keys: &[i64]) -> (Vec<mf_core::people::Person>, Vec<mf_core::people::StoredFace>, Vec<Vec<i64>>) {
    let faces: Vec<_> = keys.iter().flat_map(|k| lib.faces_of(*k).unwrap()).collect();
    let rejected = faces.iter().map(|f| lib.rejected(f.id).unwrap()).collect();
    (lib.people(true).unwrap(), faces, rejected)
}
#[test]
fn undo_restores_a_merge() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 6);
    let ids = one_each(&mut lib, &keys);
    let (a, b) = (new_person(&mut lib, &ids[..3]), new_person(&mut lib, &ids[3..5]));
    lib.edit(&Edit::Name(a, "Khaled".into())).unwrap();
    lib.edit(&Edit::Name(b, "Omar".into())).unwrap();
    lib.edit(&Edit::NotThis(vec![ids[5]], b)).unwrap();
    let before = everything(&lib, &keys);
    let (_, undo) = lib.edit_undoable(&Edit::Merge { keep: a, others: vec![b] }).unwrap();
    assert_ne!(everything(&lib, &keys), before);
    lib.restore(&undo).unwrap();
    assert_eq!(everything(&lib, &keys), before);
}
#[test]
fn undo_restores_every_other_correction() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 6);
    let ids = one_each(&mut lib, &keys);
    let (a, b) = (new_person(&mut lib, &ids[..3]), new_person(&mut lib, &ids[3..5]));
    lib.edit(&Edit::Name(a, "Khaled".into())).unwrap();
    let before = everything(&lib, &keys);
    for edit in [
        Edit::NotThis(vec![ids[0], ids[1]], a),
        Edit::NewPerson(vec![ids[2]]),
        // The last faces of an unnamed person, who then goes.
        Edit::Same(vec![ids[3], ids[4]], a),
        Edit::Name(b, "Omar".into()),
        Edit::Same(vec![ids[5]], b),
    ] {
        let (_, undo) = lib.edit_undoable(&edit).unwrap();
        assert_ne!(everything(&lib, &keys), before, "{edit:?}");
        lib.restore(&undo).unwrap();
        assert_eq!(everything(&lib, &keys), before, "{edit:?}");
    }
}
#[test]
fn undo_leaves_out_photos_that_went() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 3);
    let ids = one_each(&mut lib, &keys);
    let a = new_person(&mut lib, &ids);
    let (_, undo) = lib.edit_undoable(&Edit::NotThis(ids.clone(), a)).unwrap();
    lib.remove_keys(&[keys[0]]).unwrap();
    lib.restore(&undo).unwrap();
    assert_eq!(lib.person_files(a).unwrap().len(), 2);
    assert!(lib.face(ids[0]).unwrap().is_none());
}
#[test]
fn people_are_found_by_name() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 3);
    let ids = one_each(&mut lib, &keys);
    let (a, b) = (new_person(&mut lib, &ids[..2]), new_person(&mut lib, &ids[2..]));
    lib.edit(&Edit::Name(a, "أحمد خالد".into())).unwrap();
    lib.edit(&Edit::Name(b, "Omar".into())).unwrap();
    let found = |t: &str| lib.people_named(t).unwrap().iter().map(|p| (p.id, p.photos)).collect::<Vec<_>>();
    assert_eq!(found("احمد"), [(a, 2)]);
    assert_eq!(found("OMA"), [(b, 1)]);
    assert!(found("  ").is_empty() && found("***").is_empty() && found("x").is_empty());
    assert_eq!(lib.same_name("احمد خالد ", b).unwrap().map(|p| p.id), Some(a));
    assert!(lib.same_name("أحمد", b).unwrap().is_none(), "only the whole name");
    assert!(lib.same_name("omar", b).unwrap().is_none(), "not the person's own");
    assert!(lib.same_name("", a).unwrap().is_none());
}

fn at(x: f32, seed: i8) -> FoundFace {
    let mut f = face(seed);
    f.face.x = x;
    f
}
#[test]
fn a_new_matcher_asks_again_only_for_photos_with_faces() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    lib.put_faces(keys[0], Some(5), &[face(1)]).unwrap();
    lib.put_faces(keys[1], None, &[]).unwrap();
    assert!(asked(&lib).is_empty());
    assert_eq!(lib.start_matcher(2).unwrap(), 1);
    assert_eq!(asked(&lib), [keys[0]]);
    assert!(lib.printing_again(keys[0]).unwrap());
    assert_eq!(lib.face_counts().unwrap().0, 1, "the photo waiting counts as not done");
    assert_eq!(lib.start_matcher(2).unwrap(), 0, "only once");
    assert_eq!(lib.face_failures().unwrap(), 0);
}
#[test]
fn printing_again_keeps_people_and_names() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    let ids = one_each(&mut lib, &keys);
    let p = new_person(&mut lib, &ids);
    lib.edit(&Edit::Name(p, "Sami".into())).unwrap();
    lib.start_matcher(2).unwrap();
    let new = at(0.1, 40);
    let printed = lib.print_again(keys[0], &[new.clone()]).unwrap();
    assert_eq!(printed, vec![(ids[0], new.print)]);
    let f = lib.face(ids[0]).unwrap().unwrap();
    assert_eq!((f.person, f.sure), (Some(p), true));
    assert_eq!(lib.faces_of_person(p).unwrap().len(), 2);
    assert!(!lib.printing_again(keys[0]).unwrap());
    assert_eq!(asked(&lib), [keys[1]]);
    assert_eq!(lib.people_named("Sami").unwrap().len(), 1);
}
#[test]
fn printing_again_drops_a_lost_face_and_adds_a_new_one() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    let ids = lib.put_faces(keys[0], None, &[at(0.1, 1), at(0.6, 2)]).unwrap();
    lib.start_matcher(2).unwrap();
    let printed = lib.print_again(keys[0], &[at(0.6, 3), at(0.35, 4)]).unwrap();
    assert_eq!(printed.len(), 2);
    assert_eq!(printed[0].0, ids[1], "the face at 0.6 keeps its id");
    assert!(lib.face(ids[0]).unwrap().is_none());
    assert_eq!(lib.faces_of(keys[0]).unwrap().len(), 2);
    assert_eq!(lib.face_counts().unwrap(), (1, 1, 2));
}
#[test]
fn faces_waiting_for_new_prints_are_not_searched() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 2);
    one_each(&mut lib, &keys);
    lib.start_matcher(2).unwrap();
    lib.print_again(keys[1], &[face(9)]).unwrap();
    let store = mf_core::face_store::FaceStore::load(&lib).unwrap();
    assert_eq!(store.len(), 1);
}
#[test]
fn a_new_library_starts_with_the_matcher_it_has() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    assert_eq!(lib.start_matcher(2).unwrap(), 0);
    lib.put_faces(keys[0], None, &[face(1)]).unwrap();
    assert_eq!(lib.start_matcher(2).unwrap(), 0);
    assert!(asked(&lib).is_empty());
}
#[test]
fn levels_are_kept_per_library_and_forgotten_with_a_new_matcher() {
    use mf_core::grouping::Levels;
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    assert_eq!(lib.levels().unwrap(), Levels::DEFAULT);
    let tuned = Levels { strong: 0.5, possible: 0.42 };
    lib.set_levels(&tuned).unwrap();
    assert_eq!(lib.levels().unwrap(), tuned);
    lib.put_faces(keys[0], None, &[face(1)]).unwrap();
    lib.start_matcher(-5).unwrap();
    assert_eq!(lib.levels().unwrap(), Levels::DEFAULT);
}

// ---- The review of the matcher switch ----

#[test]
fn a_new_file_time_keeps_the_wait_for_new_prints() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    lib.put_faces(keys[0], Some(9), &[face(1)]).unwrap();
    lib.start_matcher(2).unwrap();
    let mut e = entry("p000.jpg", 1_000_000);
    e.modified = 99;
    lib.upsert(&[e]).unwrap();
    assert!(lib.printing_again(keys[0]).unwrap(), "still waiting, not just compared");
    assert_eq!(mf_core::face_store::FaceStore::load(&lib).unwrap().len(), 0);
}
#[test]
fn a_photo_that_fails_while_printing_again_keeps_no_old_print() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    lib.put_faces(keys[0], Some(9), &[face(1)]).unwrap();
    lib.start_matcher(2).unwrap();
    lib.fail_faces(keys[0], "Damaged").unwrap();
    assert!(lib.faces_of(keys[0]).unwrap().is_empty());
    assert_eq!(mf_core::face_store::FaceStore::load(&lib).unwrap().len(), 0);
    assert_eq!(lib.face_failures().unwrap(), 1);
}
#[test]
fn an_unplugged_drive_does_not_hold_up_regrouping() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 1);
    let away = d.path().join("away");
    std::fs::create_dir_all(&away).unwrap();
    let root = lib.add_root(&away, None).unwrap();
    let mut e = entry("q.jpg", 5);
    e.root = root;
    let other = lib.upsert(&[e]).unwrap()[0];
    lib.put_faces(keys[0], None, &[face(1)]).unwrap();
    lib.put_faces(other, None, &[face(2)]).unwrap();
    lib.start_matcher(2).unwrap();
    lib.set_root_online(root, false, &away).unwrap();
    lib.print_again(keys[0], &[face(3)]).unwrap();
    assert!(lib.regroup_due().unwrap());
    assert!(!lib.printing_any().unwrap());
}
#[test]
fn old_prints_are_not_used_to_offer_faces() {
    use mf_core::grouping::{unsure, Levels};
    let d = tempfile::tempdir().unwrap();
    let (mut lib, keys) = library(d.path(), 3);
    // A: an old face (photo 0) and a renewed one (photo 1). Photo 2: someone new, alike the old print.
    let spike = |n: usize| { let mut f = face(0); f.print = [0; 128]; f.print[n] = 127; f };
    let a_old = lib.put_faces(keys[0], None, &[spike(0)]).unwrap()[0];
    let a_new = lib.put_faces(keys[1], None, &[spike(5)]).unwrap()[0];
    let a = new_person(&mut lib, &[a_old, a_new]);
    lib.start_matcher(2).unwrap();
    lib.print_again(keys[1], &[spike(5)]).unwrap();
    lib.put_faces(keys[2], None, &[spike(0)]).unwrap();
    let store = mf_core::face_store::FaceStore::load(&lib).unwrap();
    let offered = unsure(&lib, &store, a, &Levels::DEFAULT, 10).unwrap();
    assert!(offered.is_empty(), "{offered:?}");
}
