# Plan 2: Scan and Browse Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The first real app: the user opens it with a password, adds folders on any drive, and can browse and search names and types while the scan runs.

**Architecture:**
- `mf-core` grows into the engine. It holds the encrypted index, the scanner, dates, previews, grouping into closed rows, and a background worker.
- A new crate, `mf-app`, is the Slint program. It talks to the worker only through messages and snapshots, so the display thread never touches files or the database.
- `mf-speedtest` stays as the measuring tool.

**Tech Stack:**
- Rust and Slint, using software drawing by default (chosen in Plan 1).
- SQLite with FTS5, encrypted.
- `image` and `jpeg-decoder` for pictures, `kamadak-exif` for dates.
- `rfd` for the folder picker, `open` for opening files in their usual program.

**Spec:** `docs/superpowers/specs/2026-12-20-offline-media-finder-design.md`. Look: `mockup-black.html`. Speed results: `docs/results/decision.md`.

**Builds on:** branch `speed-test`. Work on branch `scan-browse`, made from it.

## Global Constraints

- **Systems:** Windows 10 or newer, macOS and Linux.
- **Offline:** fully offline, with no network code. Originals are opened read-only, and this plan never writes to them.
- **Display thread:** no file, database or AI work. All background work runs at the lowest priority (`mf_core::background::lower_this_thread`).
- **Targets:**
  - Window ready under 2 s.
  - Display thread never blocked over 50 ms.
  - Name search under 0.2 s.
  - Names searchable in a new folder of 500,000 files in under 5 minutes on a hard drive.
  - Memory with the app open under 300 MB, and under 700 MB during a scan.
- **When targets conflict:** keep, in order: no freezing or stutter, then search speed, then memory, then scan speed.
- **Encryption:** the index and the saved previews are encrypted with a password asked for when the app opens. A lost password cannot be recovered.
- **Scan order:**
  1. List files.
  2. Read dates.
  3. One visit per photo.

  Each result is searchable as soon as it is saved. Rescans skip files whose size and modified time are unchanged.
- **Drives:** drives are recognised by their identity, not their letter. An unplugged drive's files are offline, never deleted. Cloud files that are not stored on the PC are listed but never opened.
- **Dates:** date priority is (1) the date inside the file, (2) the date in the file name, (3) the file date, which is marked "uncertain". The source is stored.
- **Arabic:** Arabic and other right-to-left names display correctly and can be searched. Arabic search treats أ إ آ ا, ى ي and ة ه as the same.
- **Look:**
  - Pure black, sharp corners, photos edge to edge, no side menu.
  - Titles are medium weight. Buttons are outlined. Motion is under 0.2 s.
  - Emblems appear only on the password screen (eagle mark, two names, faint cell drawing, two dim emblems), as a small eagle in the menu, and as two dim emblems at the end of the library.
- **Slint credit:** Slint's royalty-free licence requires a visible credit, which goes on the About panel.
- **Versions:** pin exact versions and commit `Cargo.lock`.

## Decisions this plan makes [Call]

1. **Closed rows:** until events exist (Plan 5), the closed rows are the spec's fallback grouping: one row per month and folder. Plan 5 replaces the grouping, not the screens.
2. **When dates are read:** dates are read in this plan, not Plan 5, because the grid is sorted by date. Event grouping stays in Plan 5.
3. **Ids:** each file gets a stable `key`, used by previews and later faces, and a date-ordered `order_id`, used by search order. When a date changes, only `order_id` changes.
4. **Picture types:** previews cover JPEG, PNG, WebP, GIF, BMP and TIFF. HEIC, RAW and video frames need extra libraries, so they are listed and searchable now, and get previews in Plan 4.
5. **Damaged files:** a file that fails or panics while its preview is made is marked failed and skipped, using `catch_unwind`. The separate analysis process is built in Plan 4, together with the AI.
6. **Preview size:** small previews are at most 384 pixels on the long side, JPEG quality 72, about 15–25 KB. Only the cover of each closed row also gets a screen-size preview of 1920 pixels.
7. **Background work:**
   - A computer with 2 cores or fewer gets one worker; others get two.
   - Pause is built in this plan.
   - Backing off when the user is active or on battery is left for Plan 8.
8. **Menu:** the menu shows only the features that exist. In this plan that is Library; People, Events and Copies appear in their own plans.
9. **Moved files:** a moved file is matched by size and a hash of parts of its content in Plan 3, which builds those hashes for copies. Until then, a moved file is removed at its old place and added at its new one, and keeps no corrections, because none exist yet.
10. **Starting without the Windows test:** the user chose to start building before the Windows speed test was run. Its results can still change the drawing method or limits later.

## Review Focus

1. A folder with 100,000 files in one directory, or 30 levels deep: the scan finishes and the window keeps responding. (Task 5)
2. A file deleted, renamed or replaced while the scan is reading it: it is skipped or rechecked, and never stops the scan. (Tasks 5 and 7)
3. An external drive unplugged during a scan, then plugged in under another letter or path: its files are shown offline, then come back without a full rescan. (Tasks 4 and 5)
4. Typing the wrong password, or a library made with another password: a clear "Wrong password" message, with no crash and no new empty library made over the old one. (Task 1)
5. File names with emoji, mixed Arabic and Latin, leading spaces, or no extension: they are stored, shown and found. (Tasks 2 and 5)

---

### Task 1: Encrypted index and password

**Files:**
- Modify: `crates/mf-core/Cargo.toml`, `crates/mf-core/src/library.rs`
- Test: `crates/mf-core/tests/password.rs`

**Interfaces:**
- **Produces:**
  - `Library::create(path: &Path, password: &str) -> Result<Library, OpenError>`
  - `Library::open(path: &Path, password: &str) -> Result<Library, OpenError>`
  - `pub enum OpenError { WrongPassword, Missing, AlreadyExists, Other(String) }`, which implements Display with plain sentences.
- **Removes:** the old `Library::open(path)`. `mf-speedtest` is changed to use a fixed test password.

- [ ] **Step 1: Choose the cipher, with a spike.**
  - Try `rusqlite` with `bundled-sqlcipher-vendored-openssl` first.
  - It must build for macOS, for Linux (in `tools/limited.sh build`) and for `x86_64-pc-windows-gnu` (`cargo zigbuild`).
  - If any of these fails, use the SQLite3 Multiple Ciphers amalgamation (MIT; it has its own AES, so no OpenSSL). Build it with `cc` in a small `crates/sqlite3mc-sys` crate, link it in place of the bundled SQLite, and set its cipher to SQLCipher-compatible.
  - Record the choice as a ruling in the ledger.
- [ ] **Step 2: Write the failing tests.**

```rust
#[test] fn create_then_open_with_password()  // create("lib.db","pass 1") → insert 1 file → drop → open(...,"pass 1") finds it by name
#[test] fn wrong_password_is_clear()          // open(...,"other") → Err(WrongPassword); file bytes unchanged afterwards
#[test] fn open_never_creates()               // open(missing) → Err(Missing); create(existing) → Err(AlreadyExists)
#[test] fn names_are_not_readable_on_disk()   // insert "سرية_الاستطلاع.jpg"; raw file bytes contain neither the UTF-8 name nor "SQLite format 3"
#[test] fn arabic_password_and_folder()       // create("مكتبة/lib.db","كلمة سر") then open works
```

- [ ] **Step 3:** Run `cargo test -p mf-core --test password`. Expected: these tests fail to compile.
- [ ] **Step 4:** Implement `create` and `open`.
  - Set the key before any other statement.
  - Map "file is not a database" to `WrongPassword`.
  - `create` refuses an existing file.
- [ ] **Step 5:** Run `cargo test -p mf-core`. Expected: all tests pass, including the earlier library tests moved to `create`.
- [ ] **Step 6: Repeat the search speed test with encryption on, as the spec requires.** Run `mf-speedtest prepare` then `search` on the Mac. Expected: the name and text searches are still under 0.2 s. Add the numbers to `docs/results/decision.md`.
- [ ] **Step 7:** Commit `feat: encrypted index with password`.

### Task 2: Index layout for real files

**Files:**
- Modify: `crates/mf-core/src/library.rs`
- Test: `crates/mf-core/tests/library.rs`

**Interfaces:**
- **Consumes:** Task 1's `Library`.
- **Produces:**
  - `pub struct Root { pub id: i64, pub path: PathBuf, pub volume: Option<String>, pub online: bool }`
  - `pub enum DateSource { Inside, Name, File }`
  - `pub struct Entry { pub root: i64, pub rel: String, pub kind: Kind, pub size: u64, pub modified: i64, pub taken_at: i64, pub date_source: DateSource, pub cloud_only: bool }`
  - `pub struct FileRow { pub key: i64, pub root: i64, pub rel: String, pub name: String, pub kind: Kind, pub size: u64, pub taken_at: i64, pub date_source: DateSource, pub state: State }`
  - `pub enum State { Ok, Offline, Failed, CloudOnly }`
  - `pub enum KindFilter { All, Only(Kind) }`
  - `Library` methods:
    - `add_root(&mut self, path: &Path, volume: Option<String>) -> Result<i64>`
    - `roots(&self) -> Result<Vec<Root>>`
    - `set_root_online(&mut self, root: i64, online: bool, path: &Path) -> Result<()>`
    - `upsert(&mut self, batch: &[Entry]) -> Result<Vec<i64>>`, which returns the keys
    - `known(&self, root: i64) -> Result<HashMap<String, (u64, i64, i64)>>`, mapping rel to (size, modified, key)
    - `remove_keys(&mut self, keys: &[i64]) -> Result<()>`
    - `set_date(&mut self, key: i64, taken_at: i64, source: DateSource) -> Result<()>`
    - `set_state(&mut self, key: i64, state: State) -> Result<()>`
    - `search(&self, text: &str, kind: KindFilter, limit: usize) -> Result<Vec<FileRow>>`, newest first
    - `between(&self, from: i64, to: i64, kind: KindFilter, limit: usize) -> Result<Vec<FileRow>>`
    - `get(&self, key: i64) -> Result<Option<FileRow>>`
    - `full_path(&self, row: &FileRow) -> Result<PathBuf>`
- **Removes:** `FileRecord` and `insert_all`. `mf-speedtest`'s fake data moves to `upsert`.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn upsert_then_find_by_name_folder_and_kind()  // search("training", Only(Photo)) excludes the .mp4 in the same folder
#[test] fn changing_a_date_keeps_the_key()             // key before == key after set_date; search order follows the new date
#[test] fn upsert_same_rel_updates_not_duplicates()    // count stays 1, size updated
#[test] fn odd_names_are_kept()                        // "😀 مهمة-Drill .JPG", " leading space.png", "NOEXT" all found by a word of their name
#[test] fn offline_root_files_are_marked()             // set_root_online(r,false) → rows from search have state Offline, still found
#[test] fn removed_keys_leave_search()                 // remove_keys → search finds nothing, count 0
```

- [ ] **Step 2:** Run the tests. Expected: compile errors for the new names.
- [ ] **Step 3: Implement the layout.**
  - `files(key INTEGER PRIMARY KEY, order_id INTEGER UNIQUE, root, rel, name, kind, size, modified, taken_at, date_source, state)`, with an index on `(root, rel)`.
  - `roots(id, path, volume, online)`.
  - The FTS `rowid` is `order_id`, made by the existing `first_id` scheme.
  - `set_date` deletes and re-inserts the FTS row under the new `order_id`.
  - The searchable words are the name, the folder path and the inside text (still empty in this plan).
- [ ] **Step 4:** Run `cargo test --workspace`. Expected: all tests pass, including `mf-speedtest` moved to `upsert`.
- [ ] **Step 5:** Commit `feat: index layout for real files`.

### Task 3: Dates

**Files:**
- Create: `crates/mf-core/src/dates.rs`
- Test: `crates/mf-core/tests/dates.rs`

**Interfaces:**
- **Produces:**
  - `pub fn date_inside(path: &Path) -> Option<i64>`. It reads EXIF DateTimeOriginal, then DateTimeDigitized, reading at most the first 256 KB. It uses OffsetTimeOriginal when present, and otherwise treats the time as UTC.
  - `pub fn date_in_name(name: &str) -> Option<i64>`
  - `pub fn best_date(path: &Path, name: &str, modified: i64) -> (i64, DateSource)`

- [ ] **Step 1: Write the failing tests.** The JPEGs are built in the test by a helper `jpeg_with_exif(date: &str, offset: Option<&str>) -> Vec<u8>`, which writes a minimal APP1 TIFF block by hand.

```rust
#[test] fn exif_date_is_read()            // "2019:06:14 10:30:00" → 2019-06-14T10:30:00Z
#[test] fn exif_offset_is_used()          // with "+03:00" → 07:30 UTC
#[test] fn names_with_dates()             // IMG_20190614_103000.jpg, IMG-20190614-WA0001.jpg, "Screenshot 2019-06-14 at 10.30.00.png", 2019-06-14 10.30.00.jpg, VID_20190614.mp4 → all 14 June 2019
#[test] fn impossible_names_are_ignored() // IMG_20191399.jpg, 1234567890.jpg, IMG_0001.JPG → None
#[test] fn priority_inside_then_name_then_file() // best_date returns Inside, then Name, then File in that order of availability
#[test] fn broken_exif_never_panics()     // truncated APP1, random bytes, empty file → None
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement with `kamadak-exif` (pinned). Name dates must fall between 1990 and the current year + 1.
- [ ] **Step 4:** Run `cargo test -p mf-core --test dates`. Expected: all tests pass.
- [ ] **Step 5:** Commit `feat: read dates inside files and in names`.

### Task 4: Drives

**Files:**
- Create: `crates/mf-core/src/drives.rs`
- Test: `crates/mf-core/tests/drives.rs`

**Interfaces:**
- **Produces:**
  - `pub fn volume_id(path: &Path) -> Option<String>`:
    - Windows: the volume serial from `GetVolumeInformationW` on the path's volume root.
    - macOS: the volume UUID from `getattrlist(ATTR_VOL_UUID)`, with fallback to the `statfs` `f_fsid`.
    - Linux: the filesystem UUID from `/dev/disk/by-uuid`, matched to the mount's device, with fallback to the `statvfs` `f_fsid`.
  - `pub fn is_cloud_only(meta: &std::fs::Metadata) -> bool`:
    - Windows: the `FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS` or `FILE_ATTRIBUTE_OFFLINE` attribute.
    - macOS: the `SF_DATALESS` flag.
    - Linux: false.
  - `pub fn find_moved_root(volume: &str, old: &Path, candidates: &[PathBuf]) -> Option<PathBuf>`. It returns the candidate on the same volume whose relative layout contains the old root's last folder name.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn same_volume_same_id()          // two tempdirs → equal Some ids
#[test] fn id_is_stable()                 // volume_id called twice → equal
#[test] fn normal_files_are_not_cloud_only()
#[test] fn moved_root_is_found()          // root "/Volumes/A/Archive" stored; candidates include "/Volumes/B/Archive" on the same volume id → returns it
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement. Use `windows-sys` features `Win32_Storage_FileSystem` on Windows and `libc` on Unix.
- [ ] **Step 4:** Run the tests. Then run `cargo zigbuild -p mf-core --target x86_64-pc-windows-gnu`. Expected: tests pass and Windows builds.
- [ ] **Step 5:** Commit `feat: recognise drives by identity`.

### Task 5: Listing files

**Files:**
- Create: `crates/mf-core/src/scan.rs`
- Test: `crates/mf-core/tests/scan.rs`

**Interfaces:**
- **Consumes:** `Library::{add_root, known, upsert, remove_keys, set_root_online}`, `drives::{volume_id, is_cloud_only}`, `dates::date_in_name`.
- **Produces:**
  - `pub struct ListReport { pub seen: u64, pub added: u64, pub changed: u64, pub removed: u64, pub unreadable: u64, pub offline: bool }`
  - `pub fn list(lib: &mut Library, root: i64, stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<ListReport>`
  - `pub fn kind_of(name: &str) -> Kind`. Photos are jpg, jpeg, png, webp, gif, bmp, tif, tiff, heic, heif, and RAW (cr2, cr3, nef, arw, dng, orf, rw2, raf). Videos are mp4, mov, m4v, avi, mkv, wmv, mts, m2ts, 3gp, webm. Documents are pdf, doc(x), xls(x), ppt(x), odt, ods, odp, txt, rtf. Everything else is Other. Case is ignored.

Listing reads only directory entries and their metadata, never file contents. New files get the date in the name when there is one, and otherwise the file date (`DateSource::File`). Writes go in batches of 1,000 inside one transaction each, so each batch becomes searchable at once.

- [ ] **Step 1: Write the failing tests** (the trees are made in a tempdir).

```rust
#[test] fn lists_every_file_with_kind()        // 3 photos, 1 video, 1 pdf, 1 zip in nested dirs → seen 6, kinds right
#[test] fn rescan_unchanged_changes_nothing()  // second list → added 0, changed 0, removed 0
#[test] fn changed_and_deleted_are_noticed()   // touch one (new size), delete one → changed 1, removed 1
#[test] fn missing_root_is_offline_not_deleted() // rename the root dir away → offline true, removed 0, files still counted
#[test] fn unreadable_folder_is_counted_and_skipped() // unix: chmod 000 subdir → unreadable 1, others listed
#[test] fn links_are_not_followed_twice()      // symlink loop a→.. → finishes, each real file once
#[test] fn deep_and_wide_trees()               // 30 levels deep, and one dir with 20,000 files → all listed
#[test] fn stop_ends_early_and_resumes()       // stop after first batch → second list completes, no duplicates
#[test] fn arabic_and_odd_names()              // "تخريج الضباط/صورة 1.jpg", "😀.png", "NOEXT" → listed and searchable
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement with `std::fs::read_dir` and a stack, without following links. Skip a file that disappears between listing and metadata. "Missing root" means the root path or its volume is not reachable.
- [ ] **Step 4:** Run `cargo test -p mf-core --test scan`. Expected: all tests pass.
- [ ] **Step 5:** Commit `feat: list files quickly and incrementally`.

### Task 6: Previews

**Files:**
- Create: `crates/mf-core/src/previews.rs`
- Modify: `crates/mf-core/src/picture.rs`
- Test: `crates/mf-core/tests/previews.rs`

**Interfaces:**
- **Consumes:** `picture::open_for_ai`, `Library` (its encrypted connection).
- **Produces:**
  - `pub fn make_small(path: &Path) -> Result<Vec<u8>, PreviewError>`. It makes a JPEG at most 384 pixels on the long side, quality 72, with the EXIF orientation applied.
  - `pub fn make_cover(path: &Path) -> Result<Vec<u8>, PreviewError>`. The same, at most 1920 pixels, quality 80.
  - `pub enum PreviewError { Unsupported, Damaged(String), Gone }`
  - `Library` methods:
    - `put_preview(&mut self, key: i64, small: &[u8]) -> Result<()>`
    - `put_cover(&mut self, key: i64, cover: &[u8]) -> Result<()>`
    - `preview(&self, key: i64) -> Result<Option<Vec<u8>>>`
    - `cover(&self, key: i64) -> Result<Option<Vec<u8>>>`
    - `needs_preview(&self, limit: usize) -> Result<Vec<FileRow>>`, newest first, photos only, not Failed, not CloudOnly, not Offline.
  - Previews are stored in the same encrypted database, in a table `previews(key PRIMARY KEY, small BLOB, cover BLOB)`.

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn small_preview_is_small()            // 4000×3000 JPEG → long side 384, 4 KB ≤ bytes ≤ 40 KB
#[test] fn orientation_is_applied()            // JPEG 400×200 with EXIF orientation 6 → preview is 192×384 (portrait)
#[test] fn other_types_work()                  // PNG, WebP, GIF, BMP, TIFF made by `image` → Ok
#[test] fn damaged_and_unsupported_are_errors() // truncated JPEG → Damaged; .heic name with JPEG-less bytes → Unsupported; missing → Gone; never panics
#[test] fn stored_previews_are_encrypted()     // put_preview, then raw db bytes do not contain the preview's JPEG start marker sequence FF D8 FF E0
#[test] fn needs_preview_skips_done_failed_offline()
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement. Read orientation with `kamadak-exif`. Encode with `image`'s JPEG encoder. Wrap decoding in `std::panic::catch_unwind`, and turn a panic into `Damaged`.
- [ ] **Step 4:** Run `cargo test -p mf-core --test previews`. Expected: all tests pass.
- [ ] **Step 5:** Commit `feat: small previews and covers in the encrypted index`.

### Task 7: Closed rows

**Files:**
- Create: `crates/mf-core/src/rows.rs`
- Test: `crates/mf-core/tests/rows.rs`

**Interfaces:**
- **Consumes:** `Library`, `FileRow`.
- **Produces:**
  - `pub struct ClosedRow { pub title: String, pub folder: String, pub first: i64, pub last: i64, pub photos: u64, pub videos: u64, pub documents: u64, pub others: u64, pub size: u64, pub preview_keys: Vec<i64>, pub cover_key: Option<i64>, pub uncertain_dates: bool }`
  - `pub fn library_rows(lib: &Library, offset: usize, count: usize) -> Result<Vec<ClosedRow>>`. Rows are newest first and are made of one month and one folder.
  - `pub fn rows_from(hits: Vec<FileRow>) -> Vec<ClosedRow>`. It groups search results the same way.
  - `pub fn row_files(lib: &Library, row: &ClosedRow, offset: usize, count: usize) -> Result<Vec<FileRow>>`
  - `Library::row_count(&self) -> Result<usize>`
  - Rows are kept in a `rows` table that `upsert`, `set_date` and `remove_keys` update in the same transaction, so `library_rows` never scans 500,000 files.
  - `preview_keys` holds up to 5 photos with previews, spread evenly through the row's time span, and skipping photos taken within the same 2 seconds as one already chosen.
  - The title is the folder's last name. When it is empty or only digits, the month name is used instead ("June 2019").

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn one_row_per_month_and_folder()       // 2 folders × 2 months → 4 rows, newest first, counts by kind right
#[test] fn previews_are_spread_and_varied()     // 100 photos over 10 days incl. a 20-photo burst in 2 s → 5 keys, at most 1 from the burst
#[test] fn rows_follow_changes()                // set_date moves a file to another month → both rows updated; remove_keys → counts drop; empty row disappears
#[test] fn titles_are_readable()                // folder "تخريج الضباط" → that title; folder "DCIM/100CANON" → "June 2019"
#[test] fn rows_are_fast()                      // 500,000 fake files over 15 years → library_rows(0, 20) under 50 ms in release
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test -p mf-core --release --test rows`. Expected: all tests pass.
- [ ] **Step 5:** Commit `feat: closed rows by month and folder`.

### Task 8: Background worker

**Files:**
- Create: `crates/mf-core/src/worker.rs`
- Test: `crates/mf-core/tests/worker.rs`

**Interfaces:**
- **Consumes:** Tasks 2–7.
- **Produces:**
  - `pub struct Worker`, with these methods:
    - `start(lib_path: PathBuf, password: String) -> Worker`. It opens its own `Library` connection.
    - `send(&self, Order)`
    - `progress(&self) -> Progress`, a snapshot that is cheap to read from the display thread.
  - `pub enum Order { AddRoot(PathBuf), Rescan, Pause, Resume, FolderFirst(i64, String), Stop }`
  - `pub struct Progress { pub step: Step, pub listed: u64, pub dated: u64, pub previewed: u64, pub total_photos: u64, pub failed: u64, pub per_second: f32, pub paused: bool, pub roots: Vec<Root>, pub changed: u64 }`
  - `pub enum Step { Idle, Listing, Dates, Previews }`
  - `Progress::checked_share(&self, folder: Option<&str>) -> f32` gives the "Checked 38%" figure.
- **Order of work:**
  1. List every root.
  2. Read dates for files whose source is `File` and that are photos or videos.
  3. Make previews, newest first. A folder sent with `FolderFirst` goes before everything else, and the cover of each closed row is made first.
- **Threads:** all worker threads call `lower_this_thread()`. One worker runs when `available_parallelism() <= 2`, otherwise two. `changed` increases whenever new results are saved, so the screen knows when to refresh.

- [ ] **Step 1: Write the failing tests** (a temporary tree with 200 small JPEGs).

```rust
#[test] fn scan_reaches_the_end()          // AddRoot → wait until Idle (timeout 60 s) → listed 200, previewed 200
#[test] fn pause_stops_progress()          // Pause during Previews → previewed unchanged over 1 s; Resume → finishes
#[test] fn folder_first_goes_first()       // FolderFirst("b") while "a" is processing → all of b previewed before a finishes
#[test] fn results_are_searchable_during_the_scan() // while step == Previews, a second Library::open finds names
#[test] fn worker_threads_are_low_priority()       // inside a worker job, this_thread_is_lowered() is true
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement. Use one channel for orders and an `Arc<Mutex<Progress>>` that is updated at most 4 times a second.
- [ ] **Step 4:** Run `cargo test -p mf-core --test worker`. Expected: all tests pass.
- [ ] **Step 5:** Commit `feat: background scan worker`.

### Task 9: App shell and password screen

**Files:**
- Create: `crates/mf-app/Cargo.toml`, `crates/mf-app/build.rs`, `crates/mf-app/src/main.rs`, `crates/mf-app/src/settings.rs`, `crates/mf-app/ui/app.slint`, `crates/mf-app/ui/lock.slint`, `crates/mf-app/ui/theme.slint`, `crates/mf-app/ui/text.slint` (every word the screens show, in one place, for translation later)
- Test: `crates/mf-app/tests/settings.rs`

**Interfaces:**
- **Consumes:** `Library::{create, open}`, `OpenError`, `Worker::start`.
- **Produces:**
  - `settings.rs`:
    - `pub struct Settings { pub index_dir: PathBuf, pub motion: bool }`
    - `Settings::load() -> Settings` and `Settings::save(&self) -> io::Result<()>`. The file is `settings.json` in the system's app-config folder, and holds no names or paths of the user's files.
    - `pub fn free_space(dir: &Path) -> Option<u64>`.
  - The Slint `App` window, with these properties and callbacks:
    - `page`: `"lock"`, `"library"`, `"group"` or `"photo"`.
    - `first-run: bool` and `lock-message: string`.
    - Callbacks `unlock(string)` and `create(string, string)`.

**Password screen** (from the mockup):
- Eagle mark over "الخلية الاعلامية" and "فرع الحماية والتدخل", the faint cell drawing behind, and the two dim emblems below.
- On first run: "Create a password", "Repeat it", and the line "This password cannot be recovered. Without it the library must be scanned again."
- Messages are exactly "Wrong password", "The two passwords are different" and "Use at least 8 characters".
- The password check runs off the display thread, and the screen shows "Opening…" meanwhile.
- After unlocking: menu with the small eagle and "Library", an "Add folder" button (an `rfd` folder dialog, run off the display thread), and an "About" panel with the Slint credit, the version and the list of included libraries.
- The index folder can be chosen in Settings. With less than 2 GB free, the app shows "Only N GB free here. Previews need about 15 KB per photo."

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn settings_round_trip()         // save then load equal, in a temp config dir set by MF_CONFIG_DIR
#[test] fn missing_settings_use_defaults()
#[test] fn free_space_is_known()         // free_space(tempdir) is Some(> 0)
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement `settings.rs`, the window, the password screen, the menu and About. Use software drawing by default.
- [ ] **Step 4:** Run the tests. Then run the app (`cargo run -p mf-app`): create a password, quit, open with a wrong password, then the right one. Take screenshots with Slint's `take_snapshot` (`MF_SNAPSHOT=lock.png`). Expected: tests pass, and the screens match the mockup.
- [ ] **Step 5:** Commit `feat: app window with password screen`.

### Task 10: Library and group screens

**Files:**
- Create: `crates/mf-app/src/library_view.rs`, `crates/mf-app/src/preview_cache.rs`, `crates/mf-app/ui/library.slint`, `crates/mf-app/ui/group.slint`, `crates/mf-app/ui/photo.slint`, `crates/mf-app/ui/scanline.slint`
- Test: `crates/mf-app/tests/preview_cache.rs`

**Interfaces:**
- **Consumes:** `rows::{library_rows, row_files}`, `Library::{preview, cover, get, full_path}`, `Grid`, `Worker::progress`.
- **Produces:**
  - `preview_cache.rs`:
    - `pub struct PreviewCache`, with `new(lib_path, password, threads)`.
    - `get(&mut self, key: i64, w: u32, h: u32) -> Option<slint::Image>`
    - `collect(&mut self) -> bool`
    - It is the Plan 1 preview loader moved here: low-priority threads, shrinking once to the exact drawn size, at most 100 kept, and decoding blobs from the database instead of files.

**Screens, as in the mockup:**
- **Library:**
  - The cover of the newest row, with its title, date, counts and an "Open" button.
  - Then the closed rows: title, date, file count, folder line, 5 previews and "+N".
  - Then the two dim emblems at the end.
  - Rows are drawn only when visible, as in Plan 1.
- **Group:** the mixed-size grid of the row's files. Videos, documents and other files show an outlined tile with the file type and name.
- **Photo:** the photo opens in the app, from the cover-size preview or the original read at screen size, with its information beside it: name, folder, date, where the date came from ("from the photo", "from the file name", or "file date, uncertain"), size and drive.
- **Other files** open in the system's normal program with `open::that_detached`, off the display thread.
- **Scan line** at the bottom, refreshed at most once a second ("Scanning 120,400 of 310,000, 38 files per second"), with "Pause" and "Scan details". The details panel shows each step's progress, speed, memory used and each drive's state.
- **Timeline** at the bottom, with year lines. Clicking it jumps to that month's first row.
- **Pointing at a file** shows its name, time and size.
- **Offline files:** dimmed, with "Drive not connected". Failed files show "Could not be read".

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn cache_returns_exact_size()      // a stored preview fetched at 213×112 → image of exactly 213×112 after collect()
#[test] fn cache_keeps_at_most_100()
#[test] fn missing_preview_is_none_not_panic()
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement the screens and the cache.
- [ ] **Step 4:** Run the tests. Then run the app on a test folder of 2,000 real-looking photos made by `mf-speedtest prepare-folder` (add this command: it writes JPEGs with EXIF dates and military folder names). Check that rows appear during the scan, a group opens, a photo opens and a PDF opens in its program. Expected: tests pass, the checks work, and the screenshots match the mockup.
- [ ] **Step 5:** Commit `feat: library, group and photo screens`.

### Task 11: Search screen

**Files:**
- Create: `crates/mf-app/src/search_view.rs`, `crates/mf-app/ui/search.slint`
- Test: `crates/mf-app/tests/search_view.rs`

**Interfaces:**
- **Consumes:** `Library::search`, `rows::rows_from`, `KindFilter`, `Progress::checked_share`.
- **Produces:**
  - `pub struct SearchRequest { pub text: String, pub kind: KindFilter }`
  - `pub fn run_search(lib: &Library, req: &SearchRequest, limit: usize) -> Result<SearchResult>`
  - `pub struct SearchResult { pub rows: Vec<ClosedRow>, pub total: usize, pub truncated: bool }`
  - Searches run on a search thread. A newer search cancels the older one, and results are shown only for the latest text.

**Screen:**
- The search box from the mockup ("Names, dates, or text inside photos"). Results appear 150 ms after the last key press.
- Kind choices: All, Photos, Videos, Documents, Other.
- Results use the same closed rows.
- While a scan runs, the result header says "Checked 38% of your folders". A row's menu has "Search this folder first", which sends `FolderFirst`.
- With no results: "No files named like this yet." During a scan it adds "Checking continues."

- [ ] **Step 1: Write the failing tests.**

```rust
#[test] fn kind_filter_applies()          // "drill" with Only(Video) → only videos
#[test] fn results_group_into_rows()      // hits from 2 folders → 2 rows, counts right
#[test] fn arabic_variants_match()        // "احمد" finds "أحمد.jpg"
#[test] fn symbols_only_find_nothing()    // "***", "\"" → empty result, no error
#[test] fn limit_marks_truncated()        // 600 hits, limit 500 → truncated true, total 500
```

- [ ] **Step 2:** Run the tests. Expected: compile errors.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the tests. Then search in the running app during a scan. Expected: tests pass, and the results and messages appear as described.
- [ ] **Step 5:** Commit `feat: search names and types`.

### Task 12: Measure, package and hand over

**Files:**
- Modify: `crates/mf-speedtest/src/main.rs` (add `scan-test`), `tools/package-windows.sh` (package `mf-app` too), `docs/results/decision.md`
- Create: `docs/results/plan-2-results.md`, `docs/how-to-use.md`

- [ ] **Step 1:** Add `mf-speedtest scan-test <folder>`. It makes 500,000 empty files in 500 folders, then times `scan::list` and the peak memory. Expected: listing under 5 minutes, memory under 700 MB.
- [ ] **Step 2:** On the Mac, with nothing else running, measure:
  - opening `mf-app` to the library with 500,000 files;
  - scrolling rows;
  - a name search;
  - memory with the app open.

  Use the Plan 1 pause log, moved into `mf-app` behind `MF_MEASURE=1`. Expected: all Plan 1 targets.
- [ ] **Step 3:** Run the same on the slowed Linux machine for opening, search and memory only. Plan 1 showed that its pause numbers are unfair. Record everything in `plan-2-results.md`.
- [ ] **Step 4:** Package the Windows app with `tools/package-windows.sh`, as `Media-Finder.zip` with `Media Finder.exe`, next to the speed test zip. Write `how-to-use.md` in plain language: unzip, open, create a password (it cannot be recovered), add a folder, search. Say what this version does not do yet.
- [ ] **Step 5:** Commit `docs: plan 2 results and first app package`.
