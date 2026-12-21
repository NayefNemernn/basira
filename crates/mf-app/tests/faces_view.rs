use mf_app::face_desk::{PhotoResult, ScoredFile};
use mf_app::faces_view::{corners, split};
use mf_core::library::{DateSource, FileRow, Kind, State};

const MARCH_2019: i64 = 1_552_000_000;

fn file(key: i64, folder: &str) -> FileRow {
    FileRow { key, root: 1, rel: format!("{folder}/{key}.jpg"), name: format!("{key}.jpg"), kind: Kind::Photo, size: 1000, taken_at: MARCH_2019 + key, date_source: DateSource::Inside, state: State::Ok }
}
fn result(files: &[(i64, &str, f32)]) -> PhotoResult {
    let files = files.iter().map(|(k, folder, score)| ScoredFile { file: file(*k, folder), face: *k, score: *score, place: [0.1, 0.1, 0.2, 0.2] }).collect();
    PhotoResult { place: [0.0; 4], files, person: None }
}
fn count(rows: &[mf_app::faces_view::MatchRow]) -> usize { rows.iter().map(|r| r.files.len()).sum() }

#[test]
fn slider_shows_fewer_and_never_mislabels() {
    let r = result(&[(1, "a", 0.8), (2, "a", 0.61), (3, "b", 0.52), (4, "b", 0.45), (5, "c", 0.41), (6, "c", 0.37)]);
    let at = |cut| { let (s, p) = split(&r, 0.5, cut); (count(&s), count(&p)) };
    assert_eq!(at(0.36), (3, 3));
    assert_eq!(at(0.4), (3, 2));
    assert_eq!(at(0.6), (2, 0));
    for cut in [0.36, 0.4, 0.5, 0.6, 0.9] {
        let (s, p) = at(cut);
        assert_eq!(s + p, r.files.iter().filter(|f| f.score >= cut).count(), "none lost above {cut}");
    }
}
#[test]
fn rows_hold_only_matching_files() {
    // The folder may hold 40 files; three match.
    let r = result(&[(7, "Drill", 0.7), (30, "Drill", 0.66), (12, "Drill", 0.6), (3, "Visit", 0.55)]);
    let (strong, _) = split(&r, 0.5, 0.4);
    assert_eq!(strong.iter().map(|m| (m.row.title.as_str(), m.row.photos)).collect::<Vec<_>>(), [("Drill", 3), ("Visit", 1)]);
    assert_eq!(strong[0].files.iter().map(|f| f.0.key).collect::<Vec<_>>(), [30, 12, 7], "newest first, as everywhere");
}
fn near(got: [f32; 4], want: [f32; 4]) { for i in 0..4 { assert!((got[i] - want[i]).abs() <= 1.0, "{got:?} is not {want:?}"); } }
#[test]
fn corners_fit_a_cropped_tile() {
    let c = corners([0.45, 0.4, 0.1, 0.2], (4000.0, 3000.0), (213.0, 112.0), true).unwrap();
    near(c, [95.9, 40.0, 21.3, 32.0]);
}
#[test]
fn a_face_at_the_top_stays_in_the_tile() {
    // The crop moves up to the edge of the picture, and no further.
    near(corners([0.45, 0.0, 0.1, 0.12], (4000.0, 3000.0), (213.0, 112.0), true).unwrap(), [95.9, 0.0, 21.3, 19.2]);
    // An unknown shape has no marks.
    assert_eq!(corners([0.4, 0.4, 0.1, 0.1], (0.0, 0.0), (213.0, 112.0), true), None);
    // A face taller than the tile: the marks stay inside it.
    let c = corners([0.2, 0.05, 0.6, 0.9], (3000.0, 4000.0), (213.0, 112.0), true).unwrap();
    assert!(c[1] >= 0.0 && c[1] + c[3] <= 112.0, "{c:?}");
}
#[test]
fn corners_fit_a_whole_photo() {
    // An upright photo in a wide frame: black bars at the sides.
    let c = corners([0.5, 0.5, 0.2, 0.1], (3000.0, 4000.0), (1000.0, 800.0), false).unwrap();
    near(c, [500.0, 400.0, 120.0, 80.0]);
}
#[test]
fn poster_grid_draws_only_what_shows() {
    let g = mf_app::faces_view::poster_grid(10_000, 1208.0);
    let most = (g.height() - 610.0) as i64;
    for scroll in (0..=most).step_by(997) {
        let seen = g.visible(scroll as f64, 610.0);
        assert!((4..=12).contains(&seen.len()), "{} at {scroll}", seen.len());
        for (_, [x, y, w, h]) in &seen {
            assert!(*x >= 0.0 && x + w <= 1208.5 && y + h > 0.0 && *y < 610.0);
            assert!((h / w - 4.0 / 3.0).abs() < 0.01, "3 wide by 4 high");
        }
    }
    assert_eq!(g.visible(g.height() - 610.0, 610.0).last().unwrap().0, 9_999);
    assert!(mf_app::faces_view::poster_grid(0, 1208.0).visible(0.0, 610.0).is_empty());
}
#[test]
fn poster_grid_is_two_wide_when_narrow() {
    let across = |w| { let v = mf_app::faces_view::poster_grid(20, w).visible(0.0, 100.0); v.len() };
    assert_eq!((across(728.0), across(1208.0)), (2, 4));
}
#[test]
fn named_months_light_up() {
    // Months 5 to 9 on the timeline; the person is in 6 and 9.
    assert_eq!(mf_app::faces_view::lit_months(5, 5, &[9, 6, 6, 40]), [false, true, false, false, true]);
}
