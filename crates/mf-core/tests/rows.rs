use mf_core::library::{DateSource, Entry, Library};
use mf_core::rows::{library_rows, row_files, rows_from};
use std::path::Path;
use tempfile::TempDir;

const JUNE_1_2019: i64 = 1_559_347_200;
const JULY_1_2019: i64 = 1_561_939_200;
const DAY: i64 = 86_400;

fn entry(rel: &str, taken_at: i64) -> Entry {
    Entry { root: 1, rel: rel.into(), kind: mf_core::scan::kind_of(rel), size: 10, modified: taken_at, taken_at, date_source: DateSource::Inside, cloud_only: false, text: String::new() }
}
fn lib() -> (Library, TempDir) {
    let d = tempfile::tempdir().unwrap();
    let mut l = Library::create(&d.path().join("lib.db"), "test pass").unwrap();
    l.add_root(Path::new("/archive"), None).unwrap();
    (l, d)
}

#[test]
fn one_row_per_month_and_folder() {
    let (mut l, _d) = lib();
    l.upsert(&[
        entry("Drill/a.jpg", JUNE_1_2019 + DAY), entry("Drill/b.jpg", JUNE_1_2019 + 2 * DAY), entry("Drill/c.mp4", JUNE_1_2019 + 3 * DAY),
        entry("Drill/d.jpg", JULY_1_2019 + DAY),
        entry("Visit/e.pdf", JUNE_1_2019 + 5 * DAY), entry("Visit/f.zip", JUNE_1_2019 + 6 * DAY),
        entry("Visit/g.jpg", JULY_1_2019 + 9 * DAY),
    ]).unwrap();
    assert_eq!(l.row_count().unwrap(), 4);
    let rows = library_rows(&l, 0, 20).unwrap();
    let titles: Vec<(&str, i64)> = rows.iter().map(|r| (r.title.as_str(), r.first)).collect();
    assert_eq!(titles, [("Visit", JULY_1_2019 + 9 * DAY), ("Drill", JULY_1_2019 + DAY), ("Visit", JUNE_1_2019 + 5 * DAY), ("Drill", JUNE_1_2019 + DAY)]);
    let june_drill = &rows[3];
    assert_eq!((june_drill.photos, june_drill.videos, june_drill.documents, june_drill.others, june_drill.size), (2, 1, 0, 0, 30));
    assert_eq!((june_drill.first, june_drill.last), (JUNE_1_2019 + DAY, JUNE_1_2019 + 3 * DAY));
    assert_eq!((rows[2].documents, rows[2].others), (1, 1));
    assert!(june_drill.preview_keys.is_empty() && june_drill.cover_key.is_none(), "no previews made yet");
    assert!(!june_drill.uncertain_dates);
    let files: Vec<String> = row_files(&l, june_drill, 0, 10).unwrap().into_iter().map(|f| f.name).collect();
    assert_eq!(files, ["c.mp4", "b.jpg", "a.jpg"]);
    assert_eq!(row_files(&l, june_drill, 1, 1).unwrap()[0].name, "b.jpg");
    assert_eq!(library_rows(&l, 1, 2).unwrap().len(), 2);
}
#[test]
fn previews_are_spread_and_varied() {
    let (mut l, _d) = lib();
    let mut files: Vec<Entry> = (0..20).map(|i| entry(&format!("Ex/burst_{i}.jpg"), JUNE_1_2019 + i / 10)).collect();
    files.extend((0..80).map(|i| entry(&format!("Ex/day_{i}.jpg"), JUNE_1_2019 + 60 + i * (10 * DAY - 60) / 79)));
    let keys = l.upsert(&files).unwrap();
    for k in &keys { l.put_preview(*k, b"p").unwrap(); }
    let row = &library_rows(&l, 0, 1).unwrap()[0];
    assert_eq!(row.preview_keys.len(), 5);
    let burst = row.preview_keys.iter().filter(|k| keys[..20].contains(k)).count();
    assert!(burst <= 1, "{burst} from the burst");
    let times: Vec<i64> = row.preview_keys.iter().map(|k| l.get(*k).unwrap().unwrap().taken_at).collect();
    assert!(times.windows(2).all(|w| w[1] - w[0] >= DAY), "{times:?}");
    assert_eq!(row.cover_key, Some(row.preview_keys[0]));
}
#[test]
fn rows_follow_changes() {
    let (mut l, _d) = lib();
    let keys = l.upsert(&[entry("Drill/a.jpg", JUNE_1_2019), entry("Drill/b.jpg", JUNE_1_2019 + DAY), entry("Drill/c.jpg", JUNE_1_2019 + 2 * DAY)]).unwrap();
    l.set_date(keys[0], JULY_1_2019 + DAY, DateSource::Name).unwrap();
    let rows = library_rows(&l, 0, 9).unwrap();
    assert_eq!(rows.iter().map(|r| r.photos).collect::<Vec<_>>(), [1, 2]);
    assert_eq!(rows[1].first, JUNE_1_2019 + DAY);
    l.remove_keys(&[keys[1]]).unwrap();
    assert_eq!(library_rows(&l, 0, 9).unwrap()[1].photos, 1);
    l.remove_keys(&[keys[0]]).unwrap();
    assert_eq!(l.row_count().unwrap(), 1, "an empty row disappears");
    let mut unsure = entry("Drill/c.jpg", JUNE_1_2019 + 2 * DAY);
    unsure.date_source = DateSource::File;
    unsure.size = 99;
    l.upsert(&[unsure]).unwrap();
    let row = &library_rows(&l, 0, 9).unwrap()[0];
    assert!(row.uncertain_dates);
    assert_eq!(row.size, 99);
}
#[test]
fn titles_are_readable() {
    let (mut l, _d) = lib();
    l.upsert(&[entry("2019/تخريج الضباط/a.jpg", JUNE_1_2019), entry("DCIM/100CANON/b.jpg", JUNE_1_2019 + 1), entry("2019/c.jpg", JUNE_1_2019 + 2), entry("d.jpg", JUNE_1_2019 + 3)]).unwrap();
    let mut titles: Vec<String> = library_rows(&l, 0, 9).unwrap().into_iter().map(|r| r.title).collect();
    titles.sort();
    assert_eq!(titles, ["June 2019", "June 2019", "June 2019", "تخريج الضباط"]);
}
#[test]
fn odd_dates_have_rows() {
    let (mut l, _d) = lib();
    l.upsert(&[entry("A/new.jpg", i64::MAX), entry("A/old.jpg", -70_000_000_000), entry("A/zero.jpg", 0)]).unwrap();
    let rows = library_rows(&l, 0, 9).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.iter().all(|r| r.photos == 1 && row_files(&l, r, 0, 9).unwrap().len() == 1));
}
#[test]
fn search_results_are_grouped_the_same_way() {
    let (mut l, _d) = lib();
    l.upsert(&[entry("Drill/a.jpg", JUNE_1_2019), entry("Drill/b.jpg", JUNE_1_2019 + DAY), entry("Drill/c.jpg", JULY_1_2019), entry("Visit/drill notes.pdf", JUNE_1_2019)]).unwrap();
    let rows = rows_from(l.search("drill", mf_core::library::KindFilter::All, 99).unwrap());
    let got: Vec<(&str, u64, u64)> = rows.iter().map(|r| (r.title.as_str(), r.photos, r.documents)).collect();
    assert_eq!(got, [("Drill", 1, 0), ("Drill", 2, 0), ("Visit", 0, 1)]);
}
#[cfg_attr(debug_assertions, ignore = "timed: run with --release")]
#[test]
fn rows_are_fast() {
    let (mut l, _d) = lib();
    let mut seed: u64 = 7;
    let mut next = move |n: u64| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) % n };
    let start = 1_104_537_600; // 2005
    let span = 15 * 365 * DAY as u64;
    let files: Vec<Entry> = (0..500_000).map(|i| entry(&format!("Archive/Event {}/IMG_{i}.jpg", next(40)), start + next(span) as i64)).collect();
    for part in files.chunks(10_000) { l.upsert(part).unwrap(); }
    let t = std::time::Instant::now();
    let rows = library_rows(&l, 0, 20).unwrap();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(rows.len(), 20);
    assert!(ms < 50.0, "{ms:.1} ms");
    let t = std::time::Instant::now();
    library_rows(&l, 3000, 20).unwrap();
    assert!(t.elapsed().as_secs_f64() * 1000.0 < 50.0, "far down the list");
}
#[test]
fn timeline_months() {
    let (mut l, _d) = lib();
    l.upsert(&[entry("A/a.jpg", JUNE_1_2019), entry("B/b.jpg", JUNE_1_2019 + DAY), entry("A/c.jpg", JULY_1_2019), entry("A/d.mp4", JULY_1_2019 + 1)]).unwrap();
    let june = 2019 * 12 + 5;
    assert_eq!(mf_core::rows::month_counts(&l).unwrap(), [(june, 2), (june + 1, 2)]);
    assert_eq!(mf_core::rows::rows_before_month(&l, june + 1).unwrap(), 0);
    assert_eq!(mf_core::rows::rows_before_month(&l, june).unwrap(), 1);
    assert_eq!(mf_core::rows::rows_before_month(&l, june - 5).unwrap(), 3);
}
#[cfg_attr(debug_assertions, ignore = "timed: run with --release")]
#[test]
fn the_last_page_of_a_huge_event_is_fast() {
    let (mut l, _d) = lib();
    let files: Vec<Entry> = (0..100_000).map(|i| entry(&format!("Big/IMG_{i}.jpg"), JUNE_1_2019 + i)).collect();
    for part in files.chunks(10_000) { l.upsert(part).unwrap(); }
    let row = library_rows(&l, 0, 1).unwrap().remove(0);
    let t = std::time::Instant::now();
    let page = mf_core::rows::row_files(&l, &row, 99_800, 200).unwrap();
    let ms = t.elapsed().as_secs_f64() * 1000.0;
    assert_eq!(page.len(), 200);
    assert!(ms < 16.0, "the last of 100,000 files took {ms:.1} ms on the display thread");
}
