# Speed test decision, 20 December 2026

**Outcome: Stop and ask the user: a real PC must decide.**

On a modern computer every target is met. On the simulated 2013 laptop, opening, memory, the uploaded-photo search and most other searches now meet their targets after three rounds of fixes. Scrolling and text search do not.

The simulation itself turned out to be unfair for pauses (explained below), so it cannot settle the question. The Windows test on the slowest team PC decides. **Windows: not tested.**

## Results after the fixes

The slowed-down machine is Linux with no graphics card, 4 GB of memory and no network, using Slint's software drawing. "2013 estimate" means 0.34 of one processor core in total. The other columns give it 0.2 and 0.6 of a core. Test data sits on the test machine's own disk.

| Target | Limit | This Mac (M5) | 2013 estimate | 0.6 core | 0.2 core |
|---|---|---|---|---|---|
| Window ready | 2 s | 1.0–2.6 s ¹ | **1.5 s** | 0.55 s | 9 s |
| Longest pause while scrolling | 50 ms | 66–98 ms ¹ | 71–171 ms | 119–150 ms | 265–850 ms |
| Longest pause, window resized | 50 ms | 50–78 ms | 213 ms | 449 ms | 329 ms |
| Search names | 200 ms | 7 ms | **190 ms** | 14 ms | 350 ms |
| Search text inside photos | 200 ms | 11 ms | 350 ms | 9 ms | 164 ms |
| Search dates | 200 ms | 0.1 ms | 17 ms | 4 ms | 23 ms |
| Search 1 million faces | 200 ms | 0.4 ms | **56 ms** | 41 ms | 1,120 ms |
| Search with an uploaded photo | 2 s | 0.12 s | **0.32–0.45 s** ² | 2.0 s | 11 s |
| Memory | 300 MB | 190–260 MB | **241 MB** | 243 MB | not read |
| First scan with all AI | — | 7,900–8,500 photos/hour ² | 720–1,550 photos/hour ² | 2,400 photos/hour | 500 photos/hour |

¹ With software drawing. On the Mac, most of its drawing time is macOS converting colours, which Linux and Windows do not do. With FemtoVG drawing, the Mac draws 59 pictures per second.

² Measured after the third fix, which finds faces in an uploaded photo once instead of twice. The 0.6-core and 0.2-core columns were measured before it. Scanning now includes the second look for small faces, which was left out before.

Bold marks results that improved from failing to passing. The full reports are in this folder. The reports from before the fixes are in `before-fixes/`.

## Why the slowed-down machine cannot judge pauses

It slows the program by giving it a fixed share of processor time in every 5 ms. A background thread at the lowest priority can still use up that share while the screen is idle. When the screen then needs to draw, the whole program is frozen until the next 5 ms. A real PC gives the processor straight back to the screen instead.

This is why the 0.6-core runs paused longer than the 0.34-core runs, and why repeating the same run gave anything from 2 to 30 s for "getting search ready". Searches and opening are less affected, because nothing else runs during them.

## What was fixed

1. **Searches:**
   - The search index is kept in date order, so the newest results come first without sorting.
   - The library file is read into memory in the background right after opening.
   - Mac: names 73 → 7 ms, text 83 → 11 ms.
2. **Uploaded photo:** large JPEGs are decoded directly at reduced size. Opening a 12 MP photo: Mac 82 → 37 ms; 2013 estimate 1.2 → 0.6 s.
3. **Faces:** faces are sorted into about 1,000 groups of similar faces and saved on disk. A search reads the closest 1 in 16 groups. Mac 3 → 0.4 ms; 2013 estimate 52–1,100 → 56 ms.
4. **Scrolling:**
   - Previews are shrunk once, in the background, to the exact size they are drawn at.
   - All background work runs at the lowest priority on Linux, macOS and Windows.
5. **Uploaded photo, second round:** a search looks for faces once, at 640 pixels, so the photo is opened at a quarter of its size. Scanning still looks a second time at 1,024 pixels to find small faces in group photos. 2013 estimate: 4.2 → 0.32–0.45 s.
6. **Opening:** the AI, faces and search index load after the window opens. This is now a rule in the design.

## Still open

- **Text search on a slow machine:** 350 ms at the 2013 estimate. The likely cause is the shared processor share described above, since it was 9 ms at 0.6 core.
- **Scrolling:** must be judged on a real PC.
- **Drawing method:** software drawing was the steadiest on the slowed machine. If team PCs have graphics cards, FemtoVG scrolls more smoothly.

## Question for the user

Run the Windows test (`Media-Finder-speed-test.zip`) on the slowest team PC and send back the results. That result decides whether to go ahead with the full app.

## Search with the encrypted index (Plan 2)

The index is now encrypted with SQLCipher 4.21. On this Mac, with 500,000 files, the slowest of 200 searches took 5.2 ms for names, 1.3 ms for text inside photos and 0.4 ms for dates. All are far under the 200 ms target.

## The first app (Plan 2)

The app opens a 500,000-file library in under 0.1 s on the Mac and 0.7 s on the slowed machine,
scrolls rows without a pause over 50 ms, even during a scan. Name search meets its 0.2 s target
on the Mac (40–60 ms) but not yet on the slowed machine (up to 330 ms). Full numbers: `plan-2-results.md`.

## Faces (Plan 3)

Faces are found after the previews, on a helper program that keeps little memory and is
restarted if a photo stops it. The user's own report showed SFace was not accurate enough on
soldiers in helmets and sunglasses, so the matcher is now EdgeFace base reduced to 128 numbers,
with levels each library tunes from its confirmed people. Full numbers: `plan-3-results.md` and
`face-accuracy.md`. Licence to confirm with the team: EdgeFace is for non-commercial use only.
