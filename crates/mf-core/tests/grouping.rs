//! Grouping faces into people, with made-up fingerprints.
use mf_core::engine::Face;
use mf_core::face_store::FaceStore;
use mf_core::grouping::{choose, join_groups, place_faces, regroup, unsure, Levels, Neighbour};
use mf_core::helper::FoundFace;
use mf_core::library::{DateSource, Entry, Kind, Library};
use mf_core::people::Edit;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::AtomicBool;

const L: Levels = Levels { strong: 0.45, possible: 0.363 };
static GO: AtomicBool = AtomicBool::new(false);

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn unit(&mut self) -> [f32; 128] {
        let v: [f32; 128] = std::array::from_fn(|_| (self.next() >> 40) as f32 / (1u64 << 23) as f32 - 1.0);
        scale(v, 1.0 / v.iter().map(|x| x * x).sum::<f32>().sqrt())
    }
}
fn scale(v: [f32; 128], by: f32) -> [f32; 128] { v.map(|x| x * by) }
fn add(a: [f32; 128], b: [f32; 128]) -> [f32; 128] { std::array::from_fn(|i| a[i] + b[i]) }
/// A face `like` this much like the person: two of them are about like² alike.
fn someone(centre: &[f32; 128], like: f32, r: &mut Rng) -> [f32; 128] {
    // The part that differs has nothing in common with the person, so the likeness is exact.
    let n = r.unit();
    let common: f32 = n.iter().zip(centre).map(|(a, b)| a * b).sum();
    let n = add(n, scale(*centre, -common));
    let len = n.iter().map(|x| x * x).sum::<f32>().sqrt();
    add(scale(*centre, like), scale(n, (1.0 - like * like).sqrt() / len))
}
fn found(v: [f32; 128]) -> FoundFace {
    FoundFace {
        face: Face { x: 0.1, y: 0.1, w: 0.2, h: 0.2, points: [[0.0; 2]; 5], score: 0.9 },
        print: mf_core::faces::pack(&v).unwrap(),
    }
}
struct World { lib: Library, store: FaceStore, _dir: tempfile::TempDir, photos: i64 }
impl World {
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let mut lib = Library::create(&dir.path().join("lib.db"), "pass word").unwrap();
        lib.add_root(dir.path(), None).unwrap();
        World { lib, store: FaceStore::default(), _dir: dir, photos: 0 }
    }
    /// Saves one photo with these faces, without grouping them.
    fn save(&mut self, faces: &[[f32; 128]]) -> Vec<i64> {
        self.photos += 1;
        let key = self.lib.upsert(&[Entry {
            root: 1, rel: format!("{}.jpg", self.photos), kind: Kind::Photo, size: 1, modified: 1, taken_at: self.photos * 1000,
            date_source: DateSource::Inside, cloud_only: false, text: String::new(),
        }]).unwrap()[0];
        let faces: Vec<FoundFace> = faces.iter().map(|v| found(*v)).collect();
        let ids = self.lib.put_faces(key, None, &faces).unwrap();
        self.store.add(&ids.iter().zip(&faces).map(|(id, f)| (*id, f.print)).collect::<Vec<_>>());
        ids
    }
    fn photo(&mut self, faces: &[[f32; 128]]) -> Vec<i64> {
        let ids = self.save(faces);
        place_faces(&mut self.lib, &self.store, &ids, &L).unwrap();
        ids
    }
    fn person(&self, face: i64) -> i64 { self.lib.face(face).unwrap().unwrap().person.unwrap() }
    fn sure(&self, face: i64) -> bool { self.lib.face(face).unwrap().unwrap().sure }
    fn path(&self) -> std::path::PathBuf { Path::new(self._dir.path()).join("lib.db") }
}
/// 20 people with 30 faces each, each face in its own photo, in the order given by `shuffle`.
fn crowd(w: &mut World, shuffle: bool) -> Vec<(usize, i64)> {
    let mut r = Rng(42);
    let centres: Vec<_> = (0..20).map(|_| r.unit()).collect();
    let mut order: Vec<usize> = (0..600).map(|i| i / 30).collect();
    if shuffle { for i in (1..order.len()).rev() { order.swap(i, (r.next() % (i as u64 + 1)) as usize); } }
    order.into_iter().map(|p| { let f = someone(&centres[p], 0.8, &mut r); (p, w.photo(&[f])[0]) }).collect()
}
fn assert_twenty_pure(w: &World, faces: &[(usize, i64)]) {
    let mut people: HashMap<i64, HashSet<usize>> = HashMap::new();
    for (p, f) in faces { people.entry(w.person(*f)).or_default().insert(*p); }
    assert!(people.values().all(|p| p.len() == 1), "mixed: {people:?}");
    assert_eq!(people.len(), 20);
}

#[test]
fn clear_groups_are_found() {
    let mut w = World::new();
    let faces = crowd(&mut w, false);
    join_groups(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert_twenty_pure(&w, &faces);
}
#[test]
fn order_does_not_matter_much() {
    let mut w = World::new();
    let faces = crowd(&mut w, true);
    join_groups(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert_twenty_pure(&w, &faces);
}
#[test]
fn one_lucky_pair_does_not_chain() {
    let n = |person, score| Neighbour { person, score };
    assert_eq!(choose(&[n(1, 0.6), n(1, 0.2), n(1, 0.2)], 0.45), None);
    assert_eq!(choose(&[n(1, 0.6), n(1, 0.5), n(1, 0.5), n(1, 0.1)], 0.45), Some(1));
    assert_eq!(choose(&[n(1, 0.5)], 0.45), Some(1), "a person with one face so far");
    assert_eq!(choose(&[n(1, 0.5), n(2, 0.7)], 0.45), Some(2));
    assert_eq!(choose(&[], 0.45), None);
    // Two people whose faces are alike in a single pair only.
    let (mut w, mut r) = (World::new(), Rng(7));
    let (a, b) = (r.unit(), r.unit());
    let first: Vec<i64> = (0..6).map(|_| w.photo(&[someone(&a, 0.85, &mut r)])[0]).collect();
    let second: Vec<i64> = (0..6).map(|_| w.photo(&[someone(&b, 0.85, &mut r)])[0]).collect();
    let bridge = w.photo(&[add(scale(b, 0.8), scale(a, 0.4))])[0];
    join_groups(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert_ne!(w.person(first[0]), w.person(second[0]));
    assert_eq!(w.person(bridge), w.person(second[0]));
}
#[test]
fn two_faces_in_one_photo_are_two_people() {
    let (mut w, mut r) = (World::new(), Rng(3));
    let c = r.unit();
    // Twins, or a photo of a photo: alike, but never the same person twice in one picture.
    let twins = w.photo(&[someone(&c, 0.95, &mut r), someone(&c, 0.95, &mut r)]);
    assert_ne!(w.person(twins[0]), w.person(twins[1]));
}
#[test]
fn rejected_person_is_never_chosen_again() {
    let (mut w, mut r) = (World::new(), Rng(5));
    let c = r.unit();
    let faces: Vec<i64> = (0..8).map(|_| w.photo(&[someone(&c, 0.9, &mut r)])[0]).collect();
    let p = w.person(faces[0]);
    w.lib.edit(&Edit::NotThis(vec![faces[3]], p)).unwrap();
    place_faces(&mut w.lib, &w.store, &[faces[3]], &L).unwrap();
    assert_ne!(w.person(faces[3]), p);
    join_groups(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert_ne!(w.person(faces[3]), w.person(faces[0]));
    regroup(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert_ne!(w.person(faces[3]), w.person(faces[0]));
    assert!(faces.iter().filter(|f| **f != faces[3]).all(|f| w.person(*f) == w.person(faces[0])));
}
#[test]
fn sure_faces_never_move() {
    let mut w = World::new();
    let faces = crowd(&mut w, false);
    // A mistake the user insists on: two different people are one, and have a name.
    let (a, b) = (w.person(faces[0].1), w.person(faces[599].1));
    w.lib.edit(&Edit::Merge { keep: a, others: vec![b] }).unwrap();
    w.lib.edit(&Edit::Name(a, "Khaled".into())).unwrap();
    w.lib.edit(&Edit::Same(faces[..4].iter().map(|f| f.1).collect(), a)).unwrap();
    let kept: Vec<i64> = faces.iter().map(|f| f.1).filter(|f| w.sure(*f)).collect();
    assert!(kept.len() > 25);
    regroup(&mut w.lib, &w.store, &Levels { strong: 0.99, possible: 0.9 }, &GO).unwrap();
    assert!(kept.iter().all(|f| w.person(*f) == a && w.sure(*f)));
    regroup(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert!(kept.iter().all(|f| w.person(*f) == a && w.sure(*f)));
    assert_eq!(w.lib.people(false).unwrap()[0].name, "Khaled");
    // The rest of the person's faces, which only the app had placed, came back too.
    assert!(faces[..30].iter().all(|f| w.person(f.1) == a));
}
#[test]
fn named_people_are_never_joined() {
    let (mut w, mut r) = (World::new(), Rng(11));
    let c = r.unit();
    let ids: Vec<i64> = (0..10).map(|_| { let f = someone(&c, 0.95, &mut r); w.save(&[f])[0] }).collect();
    let make = |w: &mut World, f: &[i64], name: &str| {
        let p = w.lib.edit(&Edit::NewPerson(f.to_vec())).unwrap().unwrap();
        w.lib.edit(&Edit::Name(p, name.into())).unwrap();
        p
    };
    let (a, b) = (make(&mut w, &ids[..5], "Hassan"), make(&mut w, &ids[5..], "Hussein"));
    join_groups(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert_eq!((w.person(ids[0]), w.person(ids[9])), (a, b));
}
#[test]
fn an_unnamed_group_joins_the_named_person() {
    let (mut w, mut r) = (World::new(), Rng(13));
    let c = r.unit();
    let ids: Vec<i64> = (0..10).map(|_| { let f = someone(&c, 0.9, &mut r); w.save(&[f])[0] }).collect();
    let a = w.lib.edit(&Edit::NewPerson(ids[..5].to_vec())).unwrap().unwrap();
    w.lib.edit(&Edit::Name(a, "Hassan".into())).unwrap();
    // A group the app itself made earlier, before it could tell: all placed at an impossible level first.
    place_faces(&mut w.lib, &w.store, &ids[5..], &Levels { strong: 1.1, possible: 1.0 }).unwrap();
    assert_ne!(w.person(ids[9]), a);
    assert!(join_groups(&mut w.lib, &w.store, &L, &GO).unwrap() >= 1);
    assert_eq!(ids.iter().map(|f| w.person(*f)).collect::<Vec<_>>(), vec![a; 10]);
    assert!(!w.sure(ids[9]), "still only a suggestion");
}
#[test]
fn a_correction_during_grouping_wins() {
    let (mut w, mut r) = (World::new(), Rng(17));
    let (c, other) = (r.unit(), r.unit());
    for _ in 0..5 { w.photo(&[someone(&c, 0.9, &mut r)]); }
    let theirs = w.photo(&[other])[0];
    let q = w.person(theirs);
    let face = w.save(&[someone(&c, 0.9, &mut r)])[0];
    // Between choosing and saving, the user says from another connection who it is.
    let path = w.path();
    mf_core::grouping::place_faces_watched(&mut w.lib, &w.store, &[face], &L, &|| {
        Library::open(&path, "pass word").unwrap().edit(&Edit::Same(vec![face], q)).unwrap();
    }).unwrap();
    assert_eq!((w.person(face), w.sure(face)), (q, true));
}
#[test]
fn unsure_leaves_out_answered_faces() {
    let (mut w, mut r) = (World::new(), Rng(19));
    let c = r.unit();
    let known: Vec<i64> = (0..5).map(|_| w.photo(&[someone(&c, 0.97, &mut r)])[0]).collect();
    let p = w.person(known[0]);
    // About 0.4 like the person: between possible and strong.
    let maybe: Vec<i64> = (0..6).map(|_| w.photo(&[someone(&c, 0.42, &mut r)])[0]).collect();
    let offered = |w: &World| unsure(&w.lib, &w.store, p, &L, 50).unwrap();
    let all = offered(&w);
    assert_eq!(all.iter().map(|x| x.0).collect::<HashSet<_>>(), maybe.iter().copied().collect());
    assert!(all.windows(2).all(|x| x[0].1 >= x[1].1), "best first");
    w.lib.edit(&Edit::Same(vec![maybe[0]], p)).unwrap();
    w.lib.edit(&Edit::NotThis(vec![maybe[1]], p)).unwrap();
    let someone_else = w.lib.edit(&Edit::NewPerson(vec![maybe[2]])).unwrap().unwrap();
    w.lib.edit(&Edit::Name(someone_else, "Omar".into())).unwrap();
    assert_eq!(offered(&w).iter().map(|x| x.0).collect::<HashSet<_>>(), maybe[3..].iter().copied().collect());
    assert_eq!(unsure(&w.lib, &w.store, p, &L, 2).unwrap().len(), 2);
}
#[test]
fn a_named_group_survives_regrouping() {
    let (mut w, mut r) = (World::new(), Rng(23));
    let c = r.unit();
    let ids: Vec<i64> = (0..30).map(|_| w.photo(&[someone(&c, 0.9, &mut r)])[0]).collect();
    let p = w.person(ids[0]);
    // Only a name: the user has not confirmed a single face.
    w.lib.edit(&Edit::Name(p, "Sara".into())).unwrap();
    regroup(&mut w.lib, &w.store, &L, &GO).unwrap();
    assert!(ids.iter().all(|f| w.person(*f) == p));
}
