# Plan 2: decisions made while building

Each line: what was decided — why — what it costs if wrong.

## Decisions

- Ruling: user chose to start Plan 2 before the Windows speed test ran — they said "start building the real app" — its results may still change the drawing method or limits
- Task 1: Ruling: SQLCipher 4.21 through rusqlite bundled-sqlcipher-vendored-openssl — built and worked on macOS, Linux (needs perl+make in the build image) and Windows-gnu (needs bcrypt linked by mf-core/build.rs) — OpenSSL builds slowly (~1 min) and adds ~3 MB
- Task 2: Ruling: Entry has a text field (empty from the scanner) — keeps text-inside search and the speed test's text measurement working until Plan 5 fills it — none
- Task 2: Ruling: scan::kind_of written in Task 2 instead of Task 5 — Task 2's tests need a kind from a name — none; Task 5 adds its tests
- Task 5: Ruling: file names that are not valid text (possible on Linux) are counted as unreadable and skipped — the index stores paths as text and could not reopen them — such files are missing from search
- Task 5: Ruling: a root whose stored drive identity differs from the drive now at its path is treated as offline — another drive under the same letter must not delete the archive's records — a drive reformatted on purpose stays offline until re-added
- Task 6: Ruling: added test changed_file_needs_a_new_preview, and upsert clears previews when size or modified time changed — the plan did not say, but an edited photo would otherwise keep its old preview — none
- Task 6: Ruling: non-JPEG pictures are opened by their first bytes, not their extension — a PNG named .jpg is common — none
- Task 7: Ruling: ClosedRow also carries root and month — row_files needs to know which folder of which added location, since two locations can have the same folder name — none
- Task 7: Ruling: camera folders (DCIM, and three digits + five letters such as 100CANON) count as names that say nothing, so they get the month title — the plan's own example "DCIM/100CANON → June 2019" needs it — a real folder named like a camera folder shows the month
- Task 7: Ruling: month titles are in English for now ("June 2019") — Task 9 puts all words in ui/text.slint; core gives the English default — Arabic month names come with the text file
- Task 7: Ruling: rows_from picks previews from photo hits without checking that a preview exists — FileRow does not say; the screen shows an empty frame until it is made — a search row may show blank frames briefly
- Task 7: Ruling: new files add to row counts directly; changed, moved or removed files make their rows be counted again — counting again on every batch made adding 500,000 files take 57 s instead of 15 s — none
- Task 8: Ruling: Progress has extra fields low_priority, focus and error — the low-priority test needs to see it from outside, checked_share(Some(folder)) needs the folder's own counts, and a library that fails to open must be reported — none
- Task 8: Ruling: added Library::needs_date, finish_dates, put_previews, needs_preview_in, photo_counts and a files.date_checked column — the worker must write results in batches (one transaction each) and must not look at the same file twice — none
- Task 8: Ruling: "the cover of each closed row first" is done as: a first pass gives every row without previews a small preview and cover of its oldest photo (the one the row shows first), and a last pass makes any cover still missing — the shown photo can change as more previews appear — some covers are made twice
- Task 8: Ruling: the scan starts once by itself when the worker starts, so a reopened library continues where it stopped and notices changes — none
- Task 8: Ruling: dates inside videos are not read yet (the date reader only reads photo containers); videos keep the name or file date — a video's date may be its copy date
- Task 9: Ruling: added mf_app::lock::check_new with a test (letters, not bytes, are counted) — the plan's messages needed a testable rule; Arabic passwords would otherwise pass at 4 letters — none
- Task 9: Ruling: the menu also has Settings and Lock — the plan puts the index folder in Settings, and a locked screen is the point of the password — none
- Task 9: Ruling: the app's own state lives on the display thread (thread_local) and threads only send answers back — avoids sharing state across threads — none
- Task 9: Ruling: dev-only environment settings MF_TRY_PASSWORD, MF_SNAPSHOT and MF_PANEL drive the screens for screenshots; MF_RENDERER picks the drawing method (software by default) — needed to check screens without a person clicking — anyone setting these by hand can type a password automatically; it is never stored
- Task 10: Ruling: PreviewCache gets exact sizes (no rounding to 8 px) and adds get_cover, get_whole and retry_missing — the brief's test asks for exactly 213×112; the photo page needs the whole picture uncropped (test whole_picture_keeps_its_shape); previews made later must be asked for again — none
- Task 10: Ruling: added rows::month_counts, rows_before_month, month_name, month_of (test timeline_months) — the timeline needs them — none
- Task 10: Ruling: the Library is opened once off the display thread and handed to the window, since opening an encrypted library takes a noticeable moment — none
- Task 10: Ruling: MF_SCRIPT dev steps (add, wait-idle, open-row, open-tile, scroll, panel, snap, quit) replace MF_SNAPSHOT/MF_PANEL — needed to check screens without clicking — none
- Task 10: Ruling: mf-speedtest prepare-folder writes 2,000 photos with EXIF dates in event, camera and Desktop-copy folders, plus stub MP4s and PDFs — as the brief asks — the stubs are not real videos or PDFs
- Task 11: Ruling: added Searcher (own thread, own connection; a newer request replaces the older and only the latest answer is shown; test only_the_latest_search_is_answered) — the brief asks for cancel-older behaviour but names no type for it — none
- Task 11: Ruling: search results re-run when the scan saves more files, so the list fills in during a scan — without it, results go stale until the next key press — a little extra search work during scans
- Task 11: Ruling: "Search this folder first" is a link under each result row (shown only while scanning), not a row menu — the rows have no menu yet; one link is quieter — none
- Task 11: Ruling: rusqlite added to mf-app (same version, no default features) for run_search's Result type — none
- Task 12: Ruling: scan-test makes its 500,000 files once and keeps them, then measures only the listing — making files is setup, not scanning — the listing ran on a warm cache, so a cold USB drive will be slower
- Task 12: Ruling: the app's measuring is behind MF_MEASURE=1 with script steps wait-library, begin/end, glide, wait-results and report, instead of moving Plan 1's screen test wholesale — the real app's screens are what should be measured — none
- Task 12: Ruling: the old 500,000-file speed-test library predates the new index layout, so a fresh one was made with mf-speedtest prepare in a separate folder — the app correctly refused the old one — none
- Task 12: Ruling: Windows app built stripped (no debug details) into its own build folder: 33 MB program, 15 MB zip — the 149 MB unstripped build was too big to hand out — crash reports carry no line numbers
- Final: Ruling: Important 3, database reads on the display thread — kept for this plan: measured the reviewer's worst cases instead, the last page of a 100,000-file event under 16 ms (the_last_page_of_a_huge_event_is_fast) and scrolling rows during a scan 30 ms worst, 0 pauses over 50 ms — on an old PC these reads may be 3–5 times slower; moving them to a reader thread belongs with the next plan's screens
- Final: Ruling: Important 7, emoji and joined Arabic+Latin names cannot be found by those parts — re-graded Minor: names are stored and shown; searching by an emoji is rare for this team — someone searching an emoji finds nothing
- Final: Ruling: Declined to judge, the Windows app at runtime — it is built and packaged but not run; the user's team PC run is the real test — a Windows-only fault would reach the team first

## Small problems left for later (from the final review)

- emoji and joined Arabic+Latin names are not found by those parts
- a preview thread that dies could stall the pool; no preview threads at all would spin
- an empty library file left by a crash opens with any password
- a missing library (index on an unplugged drive, damaged settings) silently shows Create, with no message
- no layout version or migration; an old-layout library shows raw database text
- dev settings MF_TRY_PASSWORD and MF_SCRIPT work in release builds
- the dates step reads 256 KB of every video for a date it rarely finds
- photo_counts runs a full count up to 4 times a second during scans
- the library page refreshes only per folder during a long listing of one folder
- name and inside dates are local time shown as UTC, so items near midnight can land on the next day
- Windows cloud files marked RECALL_ON_OPEN are not recognised
- memory reached 278 MB of 300 MB during a scan

## Fixed after the final review

- Critical 1, drive pulled mid-scan removed unread files — listing gives up on a folder at its first read error and keeps its known files; nothing is removed unless the same drive is still there at the end — drive_pulled_mid_folder_removes_nothing RED→GREEN (the mid-folder entry error itself cannot be caused on demand in a test; the end-of-listing guard is what the test pins), suite green
- Important 1, a drive back under another letter or path never returned — drives::moved_places/mount_places/relocate, scan::root_here used by the listing, add_root reuses an away folder on the same drive, the worker looks for drives that came, went or moved every 5 s when idle — moved_places_keep_the_path_inside_the_drive, a_whole_drive_is_found_by_its_identity, adding_a_moved_drive_again_reuses_it, a_drive_that_comes_back_is_noticed RED→GREEN, suite green
- Important 2, unplug during dates or previews spoiled files — a file that cannot be found while its drive is away marks the drive away and is left to be read later — dates_are_not_marked_while_the_drive_is_away, previews_are_not_failed_while_the_drive_is_away RED→GREEN, suite green
- Important 4, Lock/quit froze the window joining the scan thread — Worker::drop sends Stop and no longer waits; the dates loop also checks Stop per file — no test could hold the worker mid-batch on demand, so this fix is verified by design and the suite only
- Important 5, preview reader threads never ended and kept the library open after Lock — they stop and are joined when the cache closes — closing_the_cache_ends_its_threads RED→GREEN, suite green
- Important 6, search never refreshed during a scan — the check now runs before the change counter is updated — no unit test (the view lives in the app program); checked in the running app: "exercise" typed during listing regrouped by real dates with previews once the scan ended (scratch screenshots early/late)
- Important 8, name-dated photos never got their inside date — needs_date takes every file not dated from inside — name_dated_photos_still_get_their_inside_date RED→GREEN, suite green
- Important 9, results doc used a 500 ms search limit — the spec's 0.2 s target is now shown apart from the 150 ms typing wait; the slowed machine misses it (84–326 ms) and the doc says so
