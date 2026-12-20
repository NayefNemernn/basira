use mf_core::faces::{FaceHit, FaceIndex, DIM};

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
fn one_byte_per_number() { assert_eq!(filled(1_000).bytes(), 128_000); }
#[test]
fn weak_matches_are_left_out() {
    let i = filled(5_000);
    assert!(i.search(&rand_vec(777_777), 5, 2, 0.5).is_empty());
    assert_eq!(ids(i.search(&rand_vec(42), 5, 2, 0.5)), [42]);
}
