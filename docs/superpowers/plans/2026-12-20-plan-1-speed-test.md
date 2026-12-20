# Plan 1: Speed Test Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Find out, with measurements, whether the approved design can run without lag on a weak PC before the real app is built.

**Architecture:** A Rust workspace with two crates. `mf-core` holds the search index, face search, grid layout and AI engine, and is kept for the real app. `mf-speedtest` fills them with fake data, opens the approved black screen, scrolls it automatically and writes a report; it is thrown away later.

**Tech Stack:** Rust (stable), Slint, SQLite with FTS5 through `rusqlite` (`bundled`), ONNX Runtime through `ort` (`load-dynamic`), `image`, `sysinfo`, Docker for the limited machine.

**Spec:** `docs/superpowers/specs/2026-12-20-offline-media-finder-design.md`. Look: `mockup-black.html`.

## All the plans

Plans 2 to 8 are written one at a time, each after the one before it works, because the speed test can change the toolkit, AI engine or limits.

| Plan | Result the user can try | Spec sections |
|---|---|---|
| **1. Speed test (this one)** | A report: which targets pass or fail | 6, 8, 9.1 |
| 2. Scan and browse | Add folders, scan, browse, search names | 5.1, 5.2, 5.7 |
| 3. Copies | Find duplicates, clean up safely, projects | 5.8 (undo log), 5.10 |
| 4. Faces | Search by photo, People page, videos | 5.4 |
| 5. Dates, events, text | Closed event rows, text inside photos | 5.3, 5.6 |
| 6. Place and extra search | Same place, similar, combined search | 5.5, 5.9 |
| 7. Organise real files | Preview, move, undo | 5.8 |
| 8. Installers | Windows, macOS, Linux | 7, 8 |

## Global Constraints

- Windows 10 or newer, macOS and Linux.
- Fully offline: no network code in either crate. Downloads happen only in `tools/fetch.sh`, run by the developer.
- Reference library: 500,000 files and 1 million faces.
- Targets: window ready under 2 s; display thread never blocked over 50 ms; name, date, person and text search under 0.2 s; uploaded photo search under 2 s including analysis; memory with the app open under 300 MB.
- If targets conflict, keep: no freezing or stutter, then search speed, then memory, then scan speed.
- Display thread does no file, database or AI work.
- Arabic and other right-to-left file names must display and be searchable.
- Look: pure black, sharp corners, photos edge to edge, no live blur, motion under 0.2 s.
- Not measured here: memory during a scan (limit 700 MB) and scan speed. Both need the real scanner, so Plan 2 tests them.
- Sample content suits military users: training, inspections, ceremonies, courses, vehicles.
- Pin exact versions in `Cargo.toml` and commit `Cargo.lock`.

## Review Focus

1. Search text containing `"`, `*`, `-` or only spaces: returns results or nothing, never an error. (Task 1)
2. Arabic file names, and Arabic in the folder path the app runs from: search and loading still work. (Tasks 1 and 4)
3. Missing or damaged AI model: a clear message, and the rest keeps working. (Task 4)
4. Window made very narrow, or resized while scrolling: layout stays valid, no crash. (Task 3)
5. Upload of a picture with an all-black or empty face area: no crash and no nonsense "match". (Task 2)

## Files

```
Cargo.toml                         workspace
tools/fetch.sh                     downloads models and ONNX Runtime, checks SHA-256
tools/limited.sh, Dockerfile.limited   runs the test on a limited machine
crates/mf-core/src/library.rs      file records and name/date search
crates/mf-core/src/faces.rs        face fingerprints and search
crates/mf-core/src/grid.rs         positions of mixed-size tiles
crates/mf-core/src/engine.rs       loads and runs the AI models
crates/mf-speedtest/src/fake.rs    fake files, faces and previews
crates/mf-speedtest/src/report.rs  targets, pass/fail, report file
crates/mf-speedtest/src/main.rs    commands: prepare, search, ai, screen, all
crates/mf-speedtest/ui/main.slint  the approved screen
docs/results/                      reports
```

---

### Task 1: File library with fast name and date search

**Files:** Create `Cargo.toml`, `.gitignore` (`target/`, `vendor/`, `data/`), `crates/mf-core/{Cargo.toml,src/lib.rs,src/library.rs}`. Test: `crates/mf-core/tests/library.rs`.

**Interfaces, produces:**
```rust
pub enum Kind { Photo, Video, Document, Other }
pub struct FileRecord { pub name: String, pub folder: String, pub kind: Kind, pub taken_at: i64 /* unix s */, pub size: u64, pub text: String /* read inside the file, may be empty */ }
pub struct FileHit { pub id: i64, pub name: String, pub taken_at: i64 }
impl Library {
  pub fn open(path: &Path) -> rusqlite::Result<Library>;
  pub fn insert_all(&mut self, files: impl Iterator<Item = FileRecord>) -> rusqlite::Result<()>; // one transaction
  pub fn search(&self, text: &str, limit: usize) -> rusqlite::Result<Vec<FileHit>>;              // newest first
  pub fn between(&self, from: i64, to: i64, limit: usize) -> rusqlite::Result<Vec<FileHit>>;     // to is exclusive
  pub fn count(&self) -> rusqlite::Result<u64>;
}
```

- [ ] **Step 1:** Run `git init`, create the workspace and empty crate.
- [ ] **Step 2: Write the failing tests** (helper `lib_with(&[(name, taken_at)])` opens a library in a temp folder):
```rust
#[test] fn finds_by_start_of_word() { let l = lib_with(&[("IMG_4104.JPG",1),("Certificate_7.pdf",2)]); assert_eq!(names(l.search("cert",10)), ["Certificate_7.pdf"]); }
#[test] fn finds_arabic_names()     { let l = lib_with(&[("شهادة التخرج.pdf",1),("a.jpg",2)]); assert_eq!(names(l.search("التخرج",10)), ["شهادة التخرج.pdf"]); }
#[test] fn finds_text_inside()      { let l = lib_with_text(&[("IMG_1.JPG","Certificate of Training"),("IMG_2.JPG","")]); assert_eq!(names(l.search("training",10)), ["IMG_1.JPG"]); }
#[test] fn arabic_spelling_forms()  { let l = lib_with_text(&[("a.jpg","شَهَادَة إلى أحمد")]); for q in ["شهاده","الي","احمد"] { assert_eq!(l.search(q,10).unwrap().len(),1,"{q}"); } }
#[test] fn odd_text_never_errors()  { let l = lib_with(&[("a.jpg",1)]); for q in ["\"","*","-","a\"b","   ","","AND","a:b"] { assert!(l.search(q,10).is_ok(), "{q}"); } }
#[test] fn blank_text_finds_nothing(){ let l = lib_with(&[("a.jpg",1)]); assert!(l.search("  ",10).unwrap().is_empty()); }
#[test] fn newest_first_and_limited(){ let l = lib_with(&[("a 1",1),("a 3",3),("a 2",2)]); assert_eq!(names(l.search("a",2)), ["a 3","a 2"]); }
#[test] fn date_range_excludes_end() { let l = lib_with(&[("x",10),("y",20)]); assert_eq!(names(l.between(10,20,9)), ["x"]); }
#[test] fn opens_in_arabic_folder()  { let d = tempdir().unwrap(); let p = d.path().join("صور"); std::fs::create_dir(&p).unwrap(); assert!(Library::open(&p.join("i.db")).is_ok()); }
```
- [ ] **Step 3:** Run `cargo test -p mf-core --test library`. Expected: fails to compile, `Library` not found.
- [ ] **Step 4: Implement `library.rs`.** Table `files` with an index on `taken_at`; FTS5 table over `name`, `folder` and `text`, each passed through `pub fn normalise(&str) -> String` first (Arabic letter forms unified as in spec 5.6, vowel marks removed) with tokenizer `unicode61 remove_diacritics 2`. Split the query on anything not alphanumeric and normalise it the same way, then turn each word into a quoted prefix term (`"word"*`). WAL mode, `cache_size` 16 MB.
- [ ] **Step 5:** Run the same command. Expected: 9 passed.
- [ ] **Step 6:** Commit `feat: add file library with name and date search`.

### Task 2: Face search over 1 million faces

**Files:** Create `crates/mf-core/src/faces.rs`. Test: `crates/mf-core/tests/faces.rs`.

**Interfaces, produces:**
```rust
pub const DIM: usize = 128;
pub struct FaceHit { pub face: u32, pub score: f32 }  // cosine, -1.0..=1.0
impl FaceIndex {
  pub fn with_capacity(n: usize) -> FaceIndex;
  pub fn push(&mut self, v: &[f32; DIM]) -> Option<u32>;      // None if length is ~0 or not finite
  pub fn search(&self, v: &[f32; DIM], k: usize, threads: usize) -> Vec<FaceHit>; // best first
  pub fn len(&self) -> usize;
  pub fn bytes(&self) -> usize;
}
```

- [ ] **Step 1: Write the failing tests** (`rand_vec(seed)` is a deterministic helper):
```rust
#[test] fn finds_itself_first()     { let i = filled(5_000); let h = i.search(&rand_vec(1234),5,2); assert_eq!(h[0].face,1234); assert!(h[0].score>0.98); }
#[test] fn matches_exact_order()    { let i = filled(2_000); let q = rand_vec(99_999); assert!(overlap(&i.search(&q,20,2), &exact_f32_top(&q,2_000,20)) >= 18); }
#[test] fn threads_do_not_matter()  { let i = filled(5_001); let q = rand_vec(7); assert_eq!(ids(i.search(&q,10,1)), ids(i.search(&q,10,4))); }
#[test] fn empty_or_bad_is_safe()   { let mut i = FaceIndex::with_capacity(0); assert!(i.search(&rand_vec(1),5,2).is_empty()); assert_eq!(i.push(&[0.0;128]),None); assert_eq!(i.push(&[f32::NAN;128]),None); assert!(filled(10).search(&[0.0;128],5,2).is_empty()); }
#[test] fn k_larger_than_index()    { assert_eq!(filled(3).search(&rand_vec(1),50,2).len(),3); }
#[test] fn one_byte_per_number()    { assert_eq!(filled(1_000).bytes(), 128_000); }
```
- [ ] **Step 2:** Run `cargo test -p mf-core --test faces`. Expected: fails to compile.
- [ ] **Step 3: Implement `faces.rs`.** Normalise to length 1, multiply by 127 and round to `i8`; store in one flat `Vec<i8>`. Score is the `i32` dot product divided by 127². Each thread scans one slice and keeps its best `k`; merge, breaking ties by lower id. Write the loop so the compiler can vectorise it without AVX2.
- [ ] **Step 4:** Run the same command. Expected: 6 passed.
- [ ] **Step 5:** Commit `feat: add in-memory face search`.

### Task 3: Mixed-size photo grid

**Files:** Create `crates/mf-core/src/grid.rs`. Test: `crates/mf-core/tests/grid.rs`.

**Interfaces, produces:**
```rust
pub struct Tile { pub index: usize, pub x: f32, pub y: f32 /* relative to `top` */, pub w: f32, pub h: f32 }
pub struct Grid { /* constant size, no per-file storage */ }
impl Grid {
  pub fn new(count: usize, width: f32) -> Grid;      // gap 3 px
  pub fn height(&self) -> f32;
  pub fn visible(&self, top: f32, view_h: f32) -> Vec<Tile>;
}
```
The pattern repeats every 16 files on 4 rows of 6 columns, as in the mockup: file 0 is 3×2 cells; files 4, 7 and 12 are 2×1; the others are 1×1. Row height is 0.132 × width. Under 820 px wide, use 2 equal columns with row height 0.34 × width.

- [ ] **Step 1: Write the failing tests:**
```rust
#[test] fn block_is_filled()         { let t = Grid::new(16,1200.).visible(0.,1e6); assert_eq!(t.len(),16); assert!(no_overlap(&t)); assert!(covers_all_cells(&t,6,4)); }
#[test] fn only_visible_tiles()      { assert!(Grid::new(500_000,1280.).visible(3_000_000.,800.).len() < 60); }
#[test] fn every_file_appears_once() { let g = Grid::new(1_003,1000.); assert_eq!(sorted_indexes(g.visible(0.,g.height())), (0..1_003).collect::<Vec<_>>()); }
#[test] fn odd_sizes_are_safe()      { for w in [0.,1.,819.,820.,f32::NAN] { for n in [0,1,17] { let g = Grid::new(n,w); assert!(g.height().is_finite()); g.visible(-50.,800.); g.visible(1e9,800.); } } }
```
- [ ] **Step 2:** Run `cargo test -p mf-core --test grid`. Expected: fails to compile.
- [ ] **Step 3: Implement `grid.rs`.** Work out the visible blocks by arithmetic. Use `f64` inside, because 500,000 files make a page millions of pixels tall; return `y` relative to `top` and have the tests above add it back through a helper.
- [ ] **Step 4:** Run the same command. Expected: 4 passed.
- [ ] **Step 5:** Commit `feat: add mixed-size grid layout`.

### Task 4: AI engine, including old processors

**Files:** Create `tools/fetch.sh`, `tools/checksums.txt`, `crates/mf-core/src/engine.rs`. Test: `crates/mf-core/tests/engine.rs`.

**Interfaces, produces:**
```rust
pub enum EngineError { LibraryMissing(PathBuf), ModelMissing(PathBuf), ModelDamaged(PathBuf), Run(String) } // Display gives a plain sentence
impl Engine {
  pub fn load(runtime: &Path, models: &Path, threads: usize) -> Result<Engine, EngineError>;
  pub fn detect_raw(&mut self, bgr: &[f32], w: usize, h: usize) -> Result<(), EngineError>;   // timing only
  pub fn embed(&mut self, bgr_112: &[f32]) -> Result<[f32; 128], EngineError>;               // 3×112×112
}
```
`Engine` also has `pub fn time_model(&mut self, file: &Path, shape: &[usize]) -> Result<Duration, EngineError>`, which runs any other model once on blank input. It is used to time text reading (PP-OCRv5 detector, Arabic and English readers) and the DINOv2 small fingerprint.

Turning detector output into face boxes belongs to Plan 4.

- [ ] **Step 1: Write `tools/fetch.sh`.** It downloads `face_detection_yunet_2026may.onnx` (224 KB) and `face_recognition_sface_2021dec.onnx` (36.9 MB) from the official `opencv/opencv_zoo` repository, the PP-OCRv5 mobile detector, Arabic reader and English reader (ONNX files listed by RapidOCR), DINOv2 small as ONNX, and the official ONNX Runtime CPU release matching the pinned `ort`, for the chosen system, into `vendor/`. Pin the repository commit. Record SHA-256 values on the first run; every later run stops if one differs.
- [ ] **Step 2: Write the failing tests:**
```rust
#[test] fn fingerprint_is_usable()  { let mut e = engine(); let a = e.embed(&pattern(1)).unwrap(); assert!(a.iter().all(|x| x.is_finite())); assert_eq!(a, e.embed(&pattern(1)).unwrap()); assert_ne!(a, e.embed(&pattern(2)).unwrap()); }
#[test] fn detector_runs()          { assert!(engine().detect_raw(&vec![0.0; 3*640*640],640,640).is_ok()); }
#[test] fn missing_model_is_clear() { assert!(matches!(Engine::load(&rt(), Path::new("nope"),1), Err(EngineError::ModelMissing(_)))); }
#[test] fn damaged_model_is_clear() { assert!(matches!(Engine::load(&rt(), &folder_with_garbage_models(),1), Err(EngineError::ModelDamaged(_)))); }
#[test] fn arabic_folder_works()    { assert!(Engine::load(&rt(), &models_copied_to("نماذج"),1).is_ok()); }
```
- [ ] **Step 3:** Run `tools/fetch.sh && cargo test -p mf-core --test engine`. Expected: fails to compile.
- [ ] **Step 4: Implement `engine.rs`** with `ort` using `load-dynamic`. Check that files exist before loading.
- [ ] **Step 5:** Run `cargo test -p mf-core --test engine`. Expected: 5 passed.
- [ ] **Step 6: Try a processor without AVX2.** Build the engine test for Linux x86-64 in Docker and run it with `qemu-x86_64 -cpu Nehalem`. Record "works" or "illegal instruction" in `docs/results/old-cpu.md`. If it fails, repeat with ONNX Runtime built from source without AVX2, then with `tract`, and record the first that works and its speed.
- [ ] **Step 7:** Commit `feat: add offline AI engine and old processor check`.

### Task 5: The approved screen with 500,000 files

**Files:** Create `crates/mf-speedtest/{Cargo.toml,build.rs,ui/main.slint,src/main.rs,src/fake.rs,src/report.rs}`. Tests: inside `fake.rs` and `report.rs`.

**Interfaces**
- Consumes: `Library`, `FaceIndex`, `Grid`, `Engine`.
- Produces:
```rust
pub fn files(n: usize) -> impl Iterator<Item = FileRecord>; // fixed seed, 2008 to 2026, 1 in 5 names Arabic
pub fn faces(n: usize) -> FaceIndex;                         // fixed seed
pub fn previews(dir: &Path) -> io::Result<()>;               // 2,000 JPEGs 256 px wide, about 15 KB, reused; 5 covers 1920 px wide
pub struct Measure { pub name: &'static str, pub value: f64, pub unit: &'static str, pub limit: f64 }
impl Report { pub fn add(&mut self, m: Measure); pub fn passed(&self) -> bool; pub fn markdown(&self) -> String; }
```

- [ ] **Step 1: Write the failing tests:**
```rust
#[test] fn fake_files_repeat()    { assert!(files(1_000).map(|f| f.name).eq(files(1_000).map(|f| f.name))); assert!(files(1_000).filter(|f| has_arabic(&f.name)).count() >= 150); }
#[test] fn report_fails_on_limit(){ let mut r = Report::default(); r.add(m("Longest block",51.0,"ms",50.0)); assert!(!r.passed()); assert!(r.markdown().contains("FAIL")); }
```
- [ ] **Step 2:** Run `cargo test -p mf-speedtest`. Expected: fails to compile.
- [ ] **Step 3: Implement `fake.rs` and `report.rs`.** Run the tests. Expected: 2 passed. The report also lists processor, cores, memory, system and renderer.
- [ ] **Step 4: Build `main.slint`** from `mockup-black.html`: top menu, large cover with title and details, 3,000 closed event rows with 5 previews each, one opened group of 20,000 files using `Grid`, scan line refreshed once a second, and timeline. Slint gets only the tiles from `Grid::visible`. Two worker threads decode previews; the screen shows dark grey until one arrives. Keep at most 300 decoded previews.
- [ ] **Step 5: Implement the commands.**
  - `prepare`: writes fake data to `data/`.
  - `search`: 200 name, 200 text, 200 date and 200 face searches, with text on 1 in 5 files; reports the slowest of each, each against 200 ms. Looking up a named person is a simple indexed lookup, so the slower face search stands in for it.
  - `ai`: decode a 12-megapixel JPEG, detect at 640 and 1024 px, fingerprint one face, search; reports the total. Then time the text detector, each text reader and the place fingerprint on one photo, and report photos per hour for the first scan. These scan times have no pass limit.
  - `screen`: opens 1280×800, scrolls the closed rows for 15 s and the opened group for 15 s at changing speeds, resizes to 700 px and back, jumps on the timeline 20 times, then closes. A 5 ms timer on the display thread records the longest gap. Reports time to ready, longest gap, highest memory with all faces and 24 MB of reserved picture codes loaded, and saves a PNG of a view with Arabic names.
  - `all`: all of these, then writes `docs/results/<date>-<computer>.md`.
- [ ] **Step 6:** Run `cargo run --release -p mf-speedtest -- all` on this Mac. Expected: report written with every row filled. Compare the PNG with the mockup and check that Arabic letters are joined and read right to left.
- [ ] **Step 7:** Commit `feat: add speed test app with approved screen`.

### Task 6: Limited machine and decision

**Files:** Create `Dockerfile.limited`, `tools/limited.sh`, `docs/results/decision.md`.

- [ ] **Step 1: Write `tools/limited.sh`.** It runs the test in a Linux container with no network (`--network none`), `--cpuset-cpus 0,1`, `--memory 4g`, and no graphics card (a virtual display with Mesa software drawing). Limit processor time with `--cpu-period 5000 --cpu-quota 1700`, meaning about 17% of each of 2 cores. The short period matters: the default 100 ms period would create false freezes. The 17% is an estimate of a 2013 laptop compared with this Mac, not a measurement.
- [ ] **Step 2:** Run `all` once for each screen drawing method: FemtoVG, Skia, Skia software and Slint's software renderer. Expected: 4 reports. A method that cannot start or cannot draw Arabic is recorded as failed.
- [ ] **Step 3:** Repeat the best method with a quota of 1000 and of 3000, to show how much the estimate matters.
- [ ] **Step 4: Write `decision.md`:** one table of targets against results, the chosen drawing method and AI engine, and one of three outcomes:
  - **Go:** all targets pass.
  - **Go with changes:** stutter and search pass; list what is reduced (for example, a smaller cover or fewer kept previews).
  - **Stop and ask the user:** stutter or search fails after one round of fixes, or no method draws Arabic without a graphics card.
- [ ] **Step 5:** Commit `docs: record speed test results and decision`.

### Task 7: Copy for a real Windows PC

**Files:** Create `tools/package-windows.sh`, `docs/results/how-to-run.md`.

- [ ] **Step 1:** Build `x86_64-pc-windows-msvc` with `cargo-xwin` and zip the program with ONNX Runtime, models and `Run speed test.bat`, which runs `all` and keeps its window open. Results and fake data stay in the unzipped folder.
- [ ] **Step 2:** Write `how-to-run.md` in plain language: unzip, double-click, wait, send back the results file. Say that Windows may warn because the program is not signed, that it reads no personal files, and how to delete it.
- [ ] **Step 3:** Give the zip to the user for the slowest team PC. Until a report comes back, `decision.md` must say "Windows: not tested".
- [ ] **Step 4:** Commit `feat: package speed test for Windows`.
