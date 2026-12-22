# Offline Media Finder: Design

Date: 2026-12-20. Status: approved by the user on 2026-12-20, with the look in `mockup-black.html`. Extended the same day at the user's request: text inside photos, same place, closed event rows, quick folder search and extra search features. The name is a placeholder.

Labels: **[User]** = the user said it. **[Call]** = our choice, open to correction. **[Test]** = unproven until measured.

## 1. What it is and why

A desktop app that makes a very large folder (2 TB or more) of photos, videos and files easy to search and browse. [User]

- Give it a folder. It checks every subfolder. [User]
- Give it a photo. It finds the same person, or similar pictures. [User]
- Search for text seen inside a photo. [User]
- Give it a photo. It finds other photos of the same place. [User]
- Find duplicate files, tell the original from the copy, and clean up. Typical case: photos copied to the desktop for a video, then forgotten there. [User]
- Open a person and see every file that includes their face, alone or with others. [User]
- Never scroll through everything: files stay hidden inside events, with a few previews that show what is inside. [User]
- A folder of 1 TB must become searchable quickly. [User]
- Browse by date and recognise what happened, so dates become events (for example, a certificate ceremony). [User]

It is for the user and their team, who are military users. It is not for public release or sale. Sample content, wording and colours must suit that setting: training, inspections, ceremonies, courses and vehicles, in muted colours, with no family or holiday scenes. Files are on both internal and external drives. [User]

The most important requirement is that it is light, works on old PCs and does not lag. [User]

## 2. Goals, non-goals, and what would be failure

**Goals**
- Windows 10 or newer, macOS and Linux. [User]
- Fully offline, including the AI. [User] Basira never uses the internet. It talks to a phone only while you show a QR code (see `2026-12-21-send-to-phone-design.md`). [User]
- Speed targets in section 6.

**Not in the first version** [Call]
- Phone app, cloud sync, sharing, multiple users, photo editing.
- Understanding speech in videos: too slow for old PCs.
- Live camera recognition.

**Failure, even if every feature works**
- The window freezes, or the PC becomes slow during a scan.
- An original file is lost, changed or moved without approval.
- Anything is sent over the internet.

## 3. Approaches considered

| Approach | For | Against |
|---|---|---|
| **A. Native Rust app (chosen)** | Lightest; no browser engine; one codebase | More work on screens |
| B. Tauri (web-style screens) | Faster to design | On Windows it runs a Chromium engine, so memory can approach Electron's |
| C. Use digiKam | Exists and is free | Hard to learn; not built around events |

The user approved A, with Windows 10 or newer.

## 4. What the user sees

```
+--------------------------------------------------------------+
| [ Search name, text, person...        ]  [ Search by photo ] |
+-----------+--------------------------------------------------+
| All files |  2019 > June > 14 June  "Graduation"  (212)       |
| Events    |  [img][img][vid][img][pdf][img][img]              |
| People    |  [img][img][img][img][vid][img][img]              |
| Similar   |                                                  |
| Folders   |                                                  |
+-----------+--------------------------------------------------+
| Scanning: 120,400 of 310,000 files   [Pause]                 |
+--------------------------------------------------------------+
```

- **All files:** grid sorted by date; filters for type, date, folder and size.
- **Search by photo:** drop in a picture. If it has several faces, the user picks one. Choose "Same person" or "Similar picture". Results are ordered by closeness, with a strictness slider.
- **People:** faces grouped automatically. The user can name, merge, split, or say "not this person". Corrections are permanent and never overwritten by later scans.
- **Events:** suggested groups by date. The user can name, merge, split or dismiss them.
- **Opening a file:** photos open in the app; videos and documents open in the PC's normal program. [Call]
- **Languages:** English screens first, with text kept separate for translation. File names and search must support all scripts, including right-to-left. [Call]

**Look: cinematic black** [User]
- Pure black only, with photos edge to edge and no side menu. A light version is not in the first version. [Call]
- The library opens on the latest event's cover, then **closed rows, one per event**. [User: hidden, with previews] Each row shows the name, date, number of files, a short reason the files belong together (place, people, text or folder), 5 previews and "+481".
  - The 5 previews are chosen to differ from each other, not the first 5 files. Near-copies count once.
  - Opening an event shows closed groups by time of day. Opening a group shows its photos in a grid of mixed sizes. Copies and bursts stay stacked behind one photo.
  - Files without an event are grouped by month and folder, so no file is unreachable.
  - Search results and person pages use the same closed rows.
- People and events are large posters.
- Controls are black and white. Colour comes only from the photos: each event gets one colour from its cover photo, worked out during the scan and reused on the timeline. [Call]
- In person results, thin white corners mark the matched face.
- A slim timeline of the whole library stays at the bottom and lights up the months where a searched person appears. Clicking it jumps to that date.
- High-tech details: [User: more high-tech]
  - Sharp corners and fine lines instead of rounded shapes.
  - A live scan line at the bottom, refreshed at most once a second, with a "Scan details" panel: progress of each step, faces found, speed, memory used, and whether each drive is connected.
  - Event covers show counts of photos, videos, documents and people, plus total size and first and last time.
  - Pointing at a file shows its name, time and size. Opening a photo shows its full information beside it, including where the date came from.
  - Person results say "Strong match" or "Possible match", never a percentage, which would look more certain than it is. [Call]
  - The timeline has year lines and shows the file count of the month under the pointer.
- The menu stays at the top left and search at the top right. [User]
- The unit's emblems are used quietly, never as full pasted logos. [User]
  - All in one soft grey, from `assets/brand/`. No red, gold or green.
  - The password screen shows the eagle mark above "الخلية الاعلامية" and "فرع الحماية والتدخل", the media cell drawing very faintly behind, and the other two emblems small and dim below.
  - The menu has only the small eagle mark. The end of the library shows two emblems, dim. Nowhere else. [Call]
- Titles are medium weight and size, and buttons are outlined, not solid white. [User: very quiet, professional]
- Motion is under 0.2 seconds and can be turned off. No live blur or constant animation. Where looks and speed conflict, speed wins. [Call]
- The large opening photo uses its own saved screen-size preview, made only for event covers, never the original file. Step 1 must include this screen in the speed test. [Call]

**Mockup:** `mockup-black.html`, in the top folder, shows this look with drawn pictures and made-up numbers. It is for appearance only and is not app code. Where it differs from the sketch above, the mockup wins. It leaves out filters, the Folders page, the extra search features in 5.9, choosing between several faces, and editing people or events; those still belong in the app, in the same style.

## 5. How it works

### 5.1 Parts
Each part has one job and can be tested alone.

1. **Scanner:** walks folders and records path, size and dates. Stores progress so it can resume.
2. **Metadata reader:** reads dates, camera and location from inside files.
3. **Preview maker:** creates small previews and extracts video frames.
4. **Analyzer:** finds faces, creates face and image fingerprints, reads text.
5. **Index:** a SQLite database. Text search uses SQLite FTS5.
6. **Search:** answers queries from the index and memory only.
7. **Screens:** show results and never do file, database or AI work on the display thread.

Analysis runs in a separate process, so a damaged file can crash that process without closing the app. The file is marked as failed and skipped.

### 5.2 Scan order
**Searchable quickly.** Reading 1 TB takes about 3 hours on a typical hard drive, even with no AI, so the app never waits for it:
1. **List files** without opening them. Names, folders, types and file dates are searchable as they appear. Target: 500,000 files in under 5 minutes on a hard drive. [Test]
2. **Read dates** from the first part of each photo or video. Events and closed rows appear.
3. **One visit per photo:** open each photo once and do everything then: preview, faces, text detection and the picture fingerprint. Decode at reduced size, and use the preview stored inside RAW and HEIC files where there is one.
4. **Videos:** read only the needed frames, never the whole file.

Each result is searchable as soon as it is saved. Search pages say how much has been checked, for example "Checked 38% of this folder", so missing results are not mistaken for "none". "Search this folder first" moves any folder to the front of the queue.

The app processes what the user is currently viewing first. A rescan uses size and modified time to skip unchanged files. Moved files are matched by size plus a hash of parts of the content, so names and corrections are kept.

Several folders on several drives can be added. Drives are recognised by their identity, not their letter. Cloud-synced files that are not stored on the PC are listed by name but never opened, so the app does not trigger downloads. [Call]

If an external drive is unplugged, its files are shown as offline. They are never treated as deleted.

### 5.3 Dates and events
Date priority: (1) date inside the photo or video, (2) date in the file name, (3) file date. The source is stored. File dates are marked "uncertain" because copying can change them. Users can correct dates in the app; originals are not edited.

Events start as groups of files close in time. A gap of about 6 hours starts a new event, adjusted by location when available. Files with uncertain dates do not create events on their own. The suggested name uses the folder name, a named person or words found in documents. The app suggests; the user decides.

The app does not work out the type of event from the pictures alone (for example, "this looks like a wedding"). Without a useful folder, person or document text, the event is shown by its date until the user names it. [Call]

### 5.4 Faces
- Detector: YuNet (MIT, 224 KB). Recogniser: SFace (Apache 2.0, 36.9 MB) at first; replaced in Plan 3 by EdgeFace base reduced to 128 numbers (CC BY-NC-SA 4.0, 73 MB), after the user's accuracy report. Match levels start at Strong 0.46 and Possible 0.40 and are tuned per library from confirmed people. Previews are made before faces. See `docs/results/face-accuracy.md`.
- YuNet works best with faces about 10 to 300 pixels wide, so large photos are resized and checked at more than one scale.
- Each face is stored as a 128-number fingerprint, compressed to one byte per number: about 128 MB for 1 million faces. Search compares against all of them in memory.
- Videos: sample scene changes, at most 1 frame every 5 seconds and 60 frames per video. [Call]
- A person's page lists every file with a matching face, including group photos and videos, plus a "Not sure" row to confirm. No face recognition finds every single one; confirming improves later results.
- Matches are suggestions. Children, old photos, side views and masks will cause mistakes. The app never presents a match as certain.

### 5.5 Similar pictures and same place
- Copies and near-copies: a tiny perceptual hash for every photo.
- Similar pictures and places share one fingerprint, DINOv2 small (Apache 2.0, 21 million parameters), so each photo is analysed once. On by default, because the user asked for place search; it can be switched off. [Call]
- Full fingerprints (384 numbers) stay on disk. Only a 48-byte short code per photo is held in memory, about 24 MB for 500,000 photos.
- **Same place** uses, in order: GPS inside the photos; then the fingerprint; then a comparison of matching details such as corners, windows and signs in the best 100 candidates. Faces are ignored. Results say "Strong match" or "Possible match". Plain rooms and changed places will cause mistakes.
- MegaLoc was rejected as too heavy (0.2 billion parameters). EigenPlaces and CosPlace are light, but the license of their trained files is not stated. [Call]

### 5.6 Text inside photos and documents
- Read text directly from PDF and Office files where possible.
- Photos, scans and video frames: PP-OCRv5 mobile (Apache 2.0), run through ONNX Runtime. A 4.7 MB detector checks every photo for text. Only photos with text go to the readers, one for Arabic and one for English, about 8 MB each.
- This replaces Tesseract, which is made for scanned pages rather than photos. [Call]
- Text goes in the same index as file names. Results mark the word on the picture. Search forgives one wrong letter in words of 5 letters or more, because reading makes mistakes. Arabic search treats أ إ آ ا, ى ي and ة ه as the same, and ignores vowel marks.
- Handwriting, very small and blurred text will often be missed.

### 5.7 File types
Photos: JPEG, PNG, WebP, GIF, BMP, TIFF, HEIC, and the preview inside RAW files. Videos: common formats through FFmpeg. Everything else is listed and searchable by name and date.

### 5.8 Organising real files
Albums, people and events are virtual and do not touch originals. Moving files into date or event folders is a separate action: the app shows a full preview, the user approves, and every move is logged for undo. Name clashes never overwrite. Moves between drives copy, verify, then remove the original. The only files the app ever removes are confirmed copies (5.10). [Call]

### 5.9 Extra search features [Call, at the user's request to add what helps]
1. **Combine searches:** person + place + date + text + type, for example "Sara, 2019, certificate".
2. **People together:** files showing both Sara and Omar.
3. **Search by photo, one menu:** same person, same place, similar picture, same event.
4. **Jump to the moment:** a video result opens at the time the person or text appears.
5. **Copies:** see 5.10.
6. **Saved searches** that update as new files are scanned.
7. **Favourites and tags.**
8. **On this day:** events from the same date in earlier years.
9. **Search by description** ("beach at sunset"), optional and off by default. SigLIP 2 (Apache 2.0) needs about 95 MB for pictures and 283 MB for text, too much for the memory limit on weak PCs. Its Arabic must be tested before it is offered in Arabic.

### 5.10 Copies [User; details are our call]
**Finding them**
- Exact copies: compare sizes first, then a hash of small parts, then a full hash. Only files of equal size are opened, so most of the 2 TB is never read. Names do not matter.
- Near copies (resized, edited, or sent through a chat app) are listed separately. They are never selected for removal, because they are different files.

**Original or copy?** The user marks archive folders once. Files there are protected and count as originals. Otherwise the app suggests, in this order: the file in a dated or event folder rather than Desktop or Downloads; the name without "copy" or "(1)"; the oldest file date. Each suggestion shows its reason and can be swapped. With no clear reason, nothing is preselected.

**By folder.** For a forgotten folder the app says, for example: "Desktop / Training video: 140 of 142 files are already in the archive. 2 exist only here." The 2 can be moved into the archive, then the 140 removed.

**Cleaning up safely**
- A file is removable only if an identical file exists elsewhere on a drive connected now. Both are compared byte by byte just before removal.
- The last remaining file can never be removed, even if every copy is selected. Two paths to the same physical file, such as links, do not count as two copies.
- Removal means the system's Trash or Recycle Bin. If the drive has none, files go to a "Removed copies" folder on that drive. The app never deletes permanently.
- The user sees the list and the space to be freed, and approves. Everything is logged with Undo.

**Preventing new ones: Projects.** Select photos and choose "Use in a project". The app makes the copies in one folder and remembers them. "Finish project" keeps what is new, such as the finished video, and offers to remove the untouched copies.

## 6. Speed targets [Test]

Reference old PC: 2-core processor from about 2013, 4 GB memory, no graphics card, index on an internal drive. [Call]
The user has no old PC for testing. Step 1 therefore uses a virtual machine or a limited computer with 2 slow cores, 4 GB memory and no graphics acceleration. This is less reliable than real hardware, so results are called estimates until someone runs the test app on a real old PC. The test app also reports the processor and memory of each team PC. [Call]
Reference library: 500,000 files and 1 million faces.

**Rules learned from the speed test** [Test]
- The window opens first. The AI, the face index and the search index load after it, in the background.
- All background work (scanning, AI, loading, sorting faces into groups) runs at the lowest thread priority on every system, so on a slow PC it never takes processor time from the screen.
- Large JPEGs are decoded directly at reduced size for the AI.
- A search with an uploaded photo looks for faces once, at 640 pixels. Scanning looks a second time at 1,024 pixels to find small faces in group photos.
- Faces are kept sorted into groups of similar faces, saved on disk. A search reads the closest groups, about 1 in 16.
- Previews are shrunk once, in the background, to the exact size they are drawn at.

| Action | Target |
|---|---|
| Window ready | under 2 seconds |
| Scrolling | no visible stutter; display thread never blocked over 50 ms |
| Name, date, person search | under 0.2 seconds |
| Text inside photos search | under 0.2 seconds |
| Names searchable in a new folder of 500,000 files | under 5 minutes on a hard drive |
| Uploaded photo search | under 2 seconds, including analysis of the photo |
| Memory, app open | under 300 MB |
| Memory, during scan | under 700 MB |

**If the targets conflict**, keep them in this order: no freezing or stutter, then search speed, then memory, then scan speed. Switch off heavy features on weak PCs before relaxing a target. If the first two still fail in step 1, stop and take the results to the user. [Call]

The first scan has no fixed promise: it may take many hours or days. The app shows progress and an estimate. It uses low priority, one worker on old PCs, and backs off when the user is active or on battery.

Previews need about 15 KB each, or roughly 7.5 GB for 500,000 photos. The app checks free space, lets the user choose the index location and recommends an internal SSD.

## 7. Privacy and safety

- Basira never uses the internet. It talks to a phone only while you show a QR code; all of that code is in `mf-send`, and a test checks that no other part can open a connection. No telemetry and no automatic updates. Models are in the installer. Tests run with networking blocked.
- Originals are opened read-only, except for an approved move.
- Face data stays in the local index. One button deletes all face data, including from the automatic backups.
- The index and the saved previews are encrypted with a password asked for when the app opens, because the users are military. Originals are left as they are. A lost password cannot be recovered; the folder would need a new scan. Plan 2 builds this and repeats the search speed test with it on. [Call]
- The app keeps a list of every AI file and library it contains, with its source, version and checksum, so the user's organisation can review them before use. Some of the models come from Chinese research teams (PP-OCR, YuNet), which some organisations restrict. [Call]
- Database changes are crash-safe, and user names and corrections are backed up automatically.

## 8. Technology

- Language: Rust. Screens: Slint, whose royalty-free license requires visible credit.
- **Known risk:** Slint's software renderer, used without graphics acceleration, currently supports Western text only. Step 1 must test Arabic names on the test machine with the hardware renderer. If it fails, choose another native Rust toolkit before building screens.
- AI engine: ONNX Runtime through the `ort` crate. Prebuilt versions are reported to need AVX2, which processors before about 2013 may lack. Step 1 tests a build without AVX2, with the Rust engine `tract` as fallback.
- FFmpeg: LGPL build, dynamically linked, with required notices. HEIC and some video formats can have patent implications if the app is sold; not a blocker for team-only use, but review if the app is ever sold or released publicly.
- All model licenses listed allow commercial use. Recheck each exact file before release.

## 9. Build order

Each step ends with something that can be used and tested.

1. **Speed test:** scrolling mixed-size grid, large opening photo, 500,000 fake records, 1 million fake faces, Arabic file names, and the AI engine on the limited test machine (section 6). Continue only if targets look reachable.
2. **Scan and browse:** scanner, previews, grid, name and type search.
3. **Copies:** find, review, clean up, projects. Early because it needs only the scanner and solves a problem the user has today. [Call]
4. **Faces:** search by photo, people, then videos. Early because it is the first feature the user asked for and the riskiest for accuracy. [Call]
5. **Dates, events and text** inside photos and documents. Together because text such as a certificate helps name an event.
6. **Same place, similar pictures and extra search features.**
7. **Organise real files:** preview, move, undo.
8. **Installers:** Windows, macOS and Linux, with a final test on each. They are not signed at first, so Windows and Mac may show a warning on first opening. Each PC keeps its own index; nothing is shared between team members. [Call]

## 10. Testing

- Automatic tests for date reading, event grouping, resume after a crash, and moves with undo.
- A set of damaged, huge and oddly named files that must never crash the app.
- Face accuracy measured on photos the user is allowed to use, to set the default strictness.
- Speed targets checked at every step, not only at the end.
- Sending: nothing listens before "Show QR code"; wrong secrets, a second phone, numbers outside the selection, time over, Stop and Lock all get nothing; recorded traffic holds no name, content or key; copies never overwrite and leave originals unchanged.

## 11. Left to the builder

Database layout, crate choices not named here, preview format, exact thresholds, visual styling, and how faces are grouped.
