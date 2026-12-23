//! Match levels worked out from the user's own confirmed people.
use mf_core::accuracy::{Pairs, pairs, report, suggest};
use mf_core::engine::Face;
use mf_core::helper::FoundFace;
use mf_core::library::{DateSource, Entry, Kind, Library};
use mf_core::people::Edit;
use std::path::Path;

/// A library where photo `i` was taken at `times[i]` and has these faces.
fn library(dir: &Path, photos: &[(i64, Option<i64>, Vec<[i8; 128]>)]) -> (Library, Vec<Vec<i64>>) {
    let mut lib = Library::create(&dir.join("lib.db"), "pass word").unwrap();
    lib.add_root(dir, None).unwrap();
    let entries: Vec<Entry> = photos.iter().enumerate().map(|(i, p)| Entry {
        root: 1, rel: format!("Secretfolder/Secretfile{i}.jpg"), kind: Kind::Photo, size: 10, modified: 1, taken_at: p.0,
        date_source: DateSource::Inside, cloud_only: false, text: String::new(),
    }).collect();
    let keys = lib.upsert(&entries).unwrap();
    let ids = keys.iter().zip(photos).map(|(k, p)| {
        let faces: Vec<FoundFace> = p.2.iter().map(|print| FoundFace {
            face: Face { x: 0.1, y: 0.1, w: 0.2, h: 0.2, points: [[0.0; 2]; 5], score: 0.9 }, print: *print }).collect();
        lib.put_faces(*k, p.1, &faces).unwrap()
    }).collect();
    (lib, ids)
}
/// Two faces with the same `who` are alike at about 0.7; others not at all.
fn print(who: usize, photo: usize) -> [i8; 128] {
    let mut p = [0i8; 128];
    p[who] = 106;
    p[64 + photo] = 69;
    p
}
fn person(lib: &mut Library, faces: Vec<i64>, name: &str) {
    let id = lib.edit(&Edit::NewPerson(faces)).unwrap().unwrap();
    lib.edit(&Edit::Name(id, name.into())).unwrap();
}

#[test]
fn levels_follow_the_rules() {
    // 100,000 different pairs: 10 may pass Strong and 100 may pass Possible.
    let mut different = vec![0.1f32; 100_000];
    for (i, d) in different.iter_mut().take(10).enumerate() { *d = 0.60 + i as f32 * 0.001; }
    for d in &mut different[10..100] { *d = 0.50; }
    different[100] = 0.4204;
    let mut same = vec![0.8f32; 700];
    same.extend(vec![0.505f32; 200]);
    same.extend(vec![0.2f32; 100]);
    let s = suggest(&Pairs { same: same.clone(), different }).unwrap();
    assert!((s.levels.strong - 0.501).abs() < 1e-4, "{}", s.levels.strong);
    assert!((s.levels.possible - 0.421).abs() < 1e-4, "{}", s.levels.possible);
    assert!((s.found_strong - 0.9).abs() < 1e-6 && (s.found_possible - 0.9).abs() < 1e-6);
    assert!((s.wrong_strong - 0.0001).abs() < 1e-7 && (s.wrong_possible - 0.001).abs() < 1e-7);
    // Never below the matcher's lowest level.
    let s = suggest(&Pairs { same, different: vec![0.1; 20_000] }).unwrap();
    let floor = mf_core::faces::SAME_PERSON;
    assert_eq!((s.levels.strong, s.levels.possible), (floor, floor));
}
#[test]
fn bursts_are_not_counted() {
    let d = tempfile::tempdir().unwrap();
    // Two photos 5 s apart, then one an hour later.
    let (mut lib, ids) = library(d.path(), &[(100_000, None, vec![print(0, 0)]), (100_005, None, vec![print(0, 1)]), (103_600, None, vec![print(0, 2)])]);
    person(&mut lib, vec![ids[0][0], ids[1][0]], "A");
    assert!(pairs(&lib).unwrap().same.is_empty());
    let id = lib.people(true).unwrap()[0].id;
    lib.edit(&Edit::Same(vec![ids[2][0]], id)).unwrap();
    let p = pairs(&lib).unwrap();
    assert_eq!(p.same.len(), 2);
    assert!(p.same.iter().all(|s| (s - 0.7).abs() < 0.02), "{:?}", p.same);
}
#[test]
fn copies_of_one_file_are_not_counted() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(d.path(), &[(100_000, Some(7), vec![print(0, 0)]), (900_000, Some(7), vec![print(0, 0)]), (950_000, Some(8), vec![print(0, 0)])]);
    person(&mut lib, ids.concat(), "A");
    assert!(pairs(&lib).unwrap().same.is_empty(), "nor the same picture saved again");
}
#[test]
fn different_people_and_shared_photos_are_different_pairs() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(d.path(), &[(100_000, None, vec![print(0, 0)]), (200_000, None, vec![print(1, 1)]), (300_000, None, vec![print(2, 2), print(3, 2)])]);
    person(&mut lib, ids[0].clone(), "A");
    person(&mut lib, ids[1].clone(), "B");
    // One pair of two people, and one of two unconfirmed faces in one photo.
    assert_eq!(pairs(&lib).unwrap().different.len(), 2);
}
#[test]
fn too_few_answers_give_no_levels() {
    assert!(suggest(&Pairs { same: vec![0.8; 299], different: vec![0.1; 20_000] }).is_none());
    assert!(suggest(&Pairs { same: vec![0.8; 300], different: vec![0.1; 19_999] }).is_none());
    assert!(suggest(&Pairs { same: vec![0.8; 300], different: vec![0.1; 20_000] }).is_some());
}
#[test]
fn report_holds_only_numbers() {
    let d = tempfile::tempdir().unwrap();
    let photos: Vec<_> = (0..60).map(|i| (1_700_000_000 + i as i64 * 5_000, Some(i as i64), vec![print(i % 3, i)])).collect();
    let (mut lib, ids) = library(d.path(), &photos);
    for w in 0..3 { person(&mut lib, ids.iter().skip(w).step_by(3).map(|f| f[0]).collect(), &format!("Secretname{w}")); }
    let text = report(&lib).unwrap();
    assert!(text.contains("People confirmed: 3") && text.contains("Faces confirmed: 60"), "{text}");
    for secret in ["Secret", ".jpg", "2023", "17000", d.path().to_str().unwrap()] { assert!(!text.contains(secret), "{secret}: {text}"); }
}

#[test]
fn confirmed_faces_are_listed_with_their_place() {
    let dir = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(dir.path(), &[(0, Some(5), vec![print(1, 0), print(2, 0)]), (5000, None, vec![print(1, 1)])]);
    person(&mut lib, vec![ids[0][0], ids[1][0]], "A");
    let all = mf_core::accuracy::confirmed_faces(&lib).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!((all[0].taken_at, all[0].content, all[0].place), (0, Some(5), [0.1, 0.1, 0.2, 0.2]));
    assert_eq!((all[1].taken_at, all[1].content), (5000, None));
    assert_eq!(all[0].person, all[1].person);
}
#[test]
fn levels_are_tuned_from_confirmed_people_once() {
    use mf_core::grouping::Levels;
    let d = tempfile::tempdir().unwrap();
    // Ten people in 30 photos each, a day apart.
    let photos: Vec<_> = (0..300).map(|i| (1_700_000_000 + i as i64 * 86_400, Some(i as i64), vec![print(i % 10, (i / 10) % 30)])).collect();
    let (mut lib, ids) = library(d.path(), &photos);
    for w in 0..10 { person(&mut lib, ids.iter().skip(w).step_by(10).map(|f| f[0]).collect(), &format!("P{w}")); }
    let tuned = mf_core::accuracy::tuned_levels(&lib, &Levels::DEFAULT).unwrap().expect("enough is confirmed");
    assert!(tuned.possible <= tuned.strong && tuned.strong < Levels::DEFAULT.strong, "{tuned:?}");
    // Lowered at most a little below the matcher's own levels.
    assert!(tuned.strong >= Levels::DEFAULT.strong - 0.05 - 1e-6 && tuned.possible >= Levels::DEFAULT.possible - 0.05 - 1e-6, "{tuned:?}");
    assert_eq!(mf_core::accuracy::tuned_levels(&lib, &tuned).unwrap(), None, "nothing new to tune");
}
#[test]
fn too_little_confirmed_tunes_nothing() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, ids) = library(d.path(), &[(0, None, vec![print(1, 0)]), (90_000, None, vec![print(1, 1)])]);
    person(&mut lib, ids.concat(), "A");
    assert_eq!(mf_core::accuracy::tuned_levels(&lib, &mf_core::grouping::Levels::DEFAULT).unwrap(), None);
}
#[test]
fn a_few_people_do_not_tune_and_levels_never_drop_far() {
    use mf_core::grouping::Levels;
    let d = tempfile::tempdir().unwrap();
    let photos: Vec<_> = (0..300).map(|i| (1_700_000_000 + i as i64 * 86_400, Some(i as i64), vec![print(i % 5, (i / 5) % 60)])).collect();
    let (mut lib, ids) = library(d.path(), &photos);
    for w in 0..5 { person(&mut lib, ids.iter().skip(w).step_by(5).map(|f| f[0]).collect(), &format!("P{w}")); }
    assert_eq!(mf_core::accuracy::tuned_levels(&lib, &Levels::DEFAULT).unwrap(), None, "5 people are too few");
}
#[test]
fn photos_with_faces_leave_out_empty_ones() {
    let d = tempfile::tempdir().unwrap();
    let (mut lib, _) = library(d.path(), &[(10, None, vec![print(1, 0), print(2, 0)]), (20, None, vec![])]);
    let found = mf_core::accuracy::photos_with_faces(&lib).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1, 10);
    let _ = &mut lib;
}
