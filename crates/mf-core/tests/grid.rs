use mf_core::grid::{Grid, Tile};

fn overlaps(a: &Tile, b: &Tile) -> bool {
    a.x < b.x + b.w - 0.1 && b.x < a.x + a.w - 0.1 && a.y < b.y + b.h - 0.1 && b.y < a.y + a.h - 0.1
}
#[test]
fn block_is_filled() {
    let g = Grid::new(16, 1200.0);
    let t = g.visible(0.0, 1e6);
    assert_eq!(t.len(), 16);
    for i in 0..16 { for j in 0..i { assert!(!overlaps(&t[i], &t[j]), "{i} {j}"); } }
    // With the gap added back, the tiles use the whole block: 6 columns by 4 rows.
    let area: f32 = t.iter().map(|t| (t.w + 3.0) * (t.h + 3.0)).sum();
    let whole = 1203.0 * (g.height() as f32 + 3.0);
    assert!((area / whole - 1.0).abs() < 0.001, "{area} {whole}");
    assert!(t.iter().all(|t| t.x >= 0.0 && t.x + t.w <= 1200.1));
}
#[test]
fn only_visible_tiles() {
    let n = Grid::new(500_000, 1280.0).visible(3_000_000.0, 800.0).len();
    assert!(n > 10 && n < 60, "{n}");
}
#[test]
fn every_file_appears_once() {
    for w in [1000.0, 700.0] {
        let g = Grid::new(1_003, w);
        let mut i: Vec<usize> = g.visible(0.0, g.height() as f32).iter().map(|t| t.index).collect();
        i.sort();
        assert_eq!(i, (0..1_003).collect::<Vec<_>>());
    }
}
#[test]
fn positions_are_relative_to_top() {
    let g = Grid::new(5_000, 1200.0);
    let top = g.height() / 2.0;
    let (a, b) = (g.visible(top, 800.0), g.visible(top + 10.0, 800.0));
    let same = b.iter().find(|t| t.index == a[5].index).unwrap();
    assert!((a[5].y - same.y - 10.0).abs() < 0.1);
}
#[test]
fn odd_sizes_are_safe() {
    for w in [0.0, 1.0, 819.0, 820.0, f32::NAN, f32::INFINITY, -5.0] {
        for n in [0, 1, 17] {
            let g = Grid::new(n, w);
            assert!(g.height().is_finite() && g.height() >= 0.0);
            for top in [-50.0, 1e9, f64::NAN] { assert!(g.visible(top, 800.0).len() <= n); }
        }
    }
}
