use mf_core::faces::{FaceHit, FaceIndex, DIM, SAME_PERSON};

fn rand_vec(seed: u64) -> [f32; DIM] {
    let mut s = seed.wrapping_add(1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    std::array::from_fn(|_| {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        (s >> 40) as f32 / (1u64 << 23) as f32 - 1.0
    })
}
fn filled(n: usize) -> FaceIndex {
    let mut i = FaceIndex::with_capacity(n);
    for s in 0..n { i.push(&rand_vec(s as u64)).unwrap(); }
    i
}
fn ids(h: Vec<FaceHit>) -> Vec<u32> { h.into_iter().map(|h| h.face).collect() }
fn exact_f32_top(q: &[f32; DIM], n: usize, k: usize) -> Vec<u32> {
    let dot = |a: &[f32; DIM], b: &[f32; DIM]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
    let mut v: Vec<(f32, u32)> = (0..n).map(|s| { let f = rand_vec(s as u64); (dot(q, &f) / dot(&f, &f).sqrt(), s as u32) }).collect();
    v.sort_by(|a, b| b.0.total_cmp(&a.0));
    v[..k].iter().map(|x| x.1).collect()
}

#[test]
fn finds_itself_first() {
    let h = filled(5_000).search(&rand_vec(1234), 5, 2, -1.0);
    assert_eq!(h[0].face, 1234);
    assert!(h[0].score > 0.98 && h[0].score <= 1.0);
}
#[test]
fn matches_exact_order() {
    let q = rand_vec(99_999);
    let exact = exact_f32_top(&q, 2_000, 20);
    let got = ids(filled(2_000).search(&q, 20, 2, -1.0));
    assert!(got.iter().filter(|f| exact.contains(f)).count() >= 18);
}
#[test]
fn threads_do_not_matter() {
    let i = filled(5_001);
    assert_eq!(ids(i.search(&rand_vec(7), 10, 1, -1.0)), ids(i.search(&rand_vec(7), 10, 4, -1.0)));
}
#[test]
fn empty_or_bad_is_safe() {
    let mut i = FaceIndex::with_capacity(0);
    assert!(i.search(&rand_vec(1), 5, 2, -1.0).is_empty());
    assert_eq!(i.push(&[0.0; DIM]), None);
    assert_eq!(i.push(&[f32::NAN; DIM]), None);
    assert!(filled(10).search(&[0.0; DIM], 5, 2, -1.0).is_empty());
    assert!(filled(10).search(&rand_vec(1), 0, 0, -1.0).is_empty());
}
#[test]
fn k_larger_than_index() { assert_eq!(filled(3).search(&rand_vec(1), 50, 2, -1.0).len(), 3); }
#[test]
fn one_byte_per_number_plus_id() { assert_eq!(filled(1_000).bytes(), 132_000); }
#[test]
fn weak_matches_are_left_out() {
    let i = filled(5_000);
    assert!(i.search(&rand_vec(777_777), 5, 2, 0.5).is_empty());
    assert_eq!(ids(i.search(&rand_vec(42), 5, 2, 0.5)), [42]);
}

/// Faces grouped by person, like real photos: each face is its person's face plus noise.
fn people(n_people: u64, per: u64) -> Vec<[f32; DIM]> {
    (0..n_people * per).map(|i| { let (c, e) = (rand_vec(i / per + 1_000_000), rand_vec(i + 5_000_000)); std::array::from_fn(|d| c[d] + 0.6 * e[d]) }).collect()
}
fn index_of(v: &[[f32; DIM]]) -> FaceIndex { let mut i = FaceIndex::with_capacity(v.len()); for f in v { i.push(f).unwrap(); } i }
fn new_face_of(person: u64) -> [f32; DIM] { let (c, e) = (rand_vec(person + 1_000_000), rand_vec(person + 9_000_000)); std::array::from_fn(|d| c[d] + 0.6 * e[d]) }

#[test]
fn organised_search_finds_the_same_faces() {
    let faces = people(400, 50);
    let (full, mut fast) = (index_of(&faces), index_of(&faces));
    fast.organise(64, 2);
    let mut same = 0;
    for p in 0..100 {
        let q = new_face_of(p * 4);
        let want = ids(full.search(&q, 10, 2, SAME_PERSON));
        let got = ids(fast.search(&q, 10, 2, SAME_PERSON));
        assert_eq!(want.len(), 10);
        same += got.iter().filter(|f| want.contains(f)).count();
        assert!(got.iter().all(|f| *f as u64 / 50 == p * 4), "other person found for {p}");
    }
    assert!(same >= 950, "{same} of 1000");
}
#[test]
fn organised_keeps_ids_and_finds_new_faces() {
    let faces = people(100, 20);
    let mut i = index_of(&faces);
    i.organise(16, 2);
    assert_eq!(ids(i.search(&faces[1234], 1, 2, SAME_PERSON)), [1234]);
    let later = new_face_of(5_000);
    assert_eq!(i.push(&later), Some(2000));
    assert_eq!(ids(i.search(&later, 1, 1, SAME_PERSON)), [2000]);
    assert_eq!(i.len(), 2001);
}
#[test]
fn organise_handles_tiny_indexes() {
    let mut empty = FaceIndex::default();
    empty.organise(64, 2);
    assert!(empty.search(&rand_vec(1), 5, 2, -1.0).is_empty());
    let mut three = filled(3);
    three.organise(64, 4);
    assert_eq!(three.search(&rand_vec(1), 5, 2, -1.0).len(), 3);
}
#[test]
fn saved_index_loads_the_same() {
    let d = tempfile::tempdir().unwrap();
    let p = d.path().join("وجوه.bin");
    let faces = people(50, 20);
    let mut i = index_of(&faces);
    i.organise(8, 2);
    i.push(&new_face_of(9_999)).unwrap();
    i.save(&p).unwrap();
    let back = FaceIndex::load(&p).unwrap();
    for q in [new_face_of(3), new_face_of(9_999), faces[7]] {
        assert_eq!(back.search(&q, 5, 2, -1.0), i.search(&q, 5, 2, -1.0));
    }
    std::fs::write(&p, b"MFFACES1 but cut short").unwrap();
    assert!(FaceIndex::load(&p).is_err());
}

fn packed(seed: u64) -> [i8; DIM] { mf_core::faces::pack(&rand_vec(seed)).unwrap() }

#[test]
fn removed_faces_are_never_found() {
    let mut i = filled(3_000);
    i.organise(30, 2);
    for s in 3_000..3_100 { i.insert(s, &packed(s as u64)); }
    let gone = [5, 1_500, 2_999, 3_000, 3_099];
    i.remove(&gone.into_iter().collect());
    assert_eq!(i.len(), 3_095);
    for g in gone { assert!(!ids(i.search(&rand_vec(g as u64), 5, 2, -1.0)).contains(&g)); }
    for s in [0, 4, 6, 1_499, 1_501, 2_998, 3_001, 3_098] { assert_eq!(i.search(&rand_vec(s as u64), 1, 2, -1.0)[0].face, s); }
    i.remove(&(0..3_100).collect());
    assert!(i.is_empty() && i.search(&rand_vec(1), 5, 2, -1.0).is_empty());
}
#[test]
fn ids_need_not_be_in_order() {
    let mut i = FaceIndex::with_capacity(3);
    for id in [7, 3, 900] { i.insert(id, &packed(id as u64)); }
    for id in [7, 3, 900] { assert_eq!(i.search_packed(&packed(id as u64), 1, 1, 0.9)[0].face, id); }
}
#[test]
fn low_scores_do_not_fill_the_list() {
    let i = filled(50_000);
    let start = std::time::Instant::now();
    let hits = i.search(&rand_vec(77), 5_000, 1, 0.9);
    assert_eq!(ids(hits), [77]);
    // Keeping 5,000 useless faces in order is what would take long.
    assert!(start.elapsed().as_millis() < 500, "{:?}", start.elapsed());
}
