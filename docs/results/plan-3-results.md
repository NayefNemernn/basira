# Plan 3 results: faces

Measured on 21 December 2026 with release builds. The app's own measuring (`MF_MEASURE=1`)
times each answer from the click, and records a beat every 5 ms on the display thread.
A page answer is noticed by the measuring script up to 0.6 s late, so short People times on the
slowed machine may be a little shorter than shown.

Two libraries were used:
- **Large:** made up by `mf-speedtest people-library`: 500,000 files, 400,000 photos with
  1 million faces, and 2,000 named people. One person is in 20,000 photos. The made-up drive
  is not connected, so nothing is scanned during the measuring.
- **Small:** 48 copies of the NASA test photos, with real faces, scanned from the start.

## This Mac (Apple processor)

| Check | Result | Limit |
|---|---|---|
| Opening the large library after the password | 48–52 ms | 2000 ms |
| People page, 2,000 people | 54–93 ms | 200 ms |
| One person in 20,000 photos | 209–270 ms | 200 ms |
| One person in about 500 photos | 25–99 ms | 200 ms |
| Longest pause scrolling People, and scrolling the person in 20,000 photos | 31–32 ms, none over 50 ms | 50 ms |
| Search with an uploaded 12 MP photo, first time | 574–666 ms | 2000 ms |
| The same, straight after unlocking (the million faces are still being read) | 3.1 s | 2000 ms |
| The same, second and third time | 88–123 ms | 2000 ms |
| Memory with the large library open (private memory) | 270–306 MB | 300 MB |
| Memory during a faces scan, two helpers included (private memory) | 541 MB | 700 MB |

Before this plan's fixes, memory during a faces scan was about 1,100 MB: the Mac kept freed
memory in each helper. Each helper now gives memory back after every photo, at a cost of
roughly 20–30% in face speed on a Mac only.

The app's own memory figure counts files that several processes share once for each of them,
so it shows 700–800 MB where the private memory, as Activity Monitor shows it, is 541 MB.

## Very large libraries: three slowdowns found and fixed

With 400,000 photos, three pieces of background work were far slower than with small libraries:

| Work | Before | After |
|---|---|---|
| Counting photos for the progress line | 2.5 s, up to 4 times a second, and every 5 s when idle | 0.2 s, at most 5% of the scan's time, never when idle |
| Finding the next photos for previews | 1.1 s for every 16 photos | 0.24 s for every 512 |
| Finding the next files for dates | 0.15 s for every 64 files | 0.15 s for every 512 |

Without these fixes, a first scan of a 1–2 TB drive would have spent hours counting, and an
idle Basira would have kept one processor core half busy.

## The slowed Linux machine (2 cores at 0.34 of their speed, 4 GB, no graphics card, no network)

Plan 1 showed this machine is slower than a real old PC, so these are a warning, not a verdict.

| Check | Large library | Small library | Limit |
|---|---|---|---|
| Opening after the password | 0.96–1.9 s | 1.6 s | 2 s |
| People page | 1.0–1.2 s | 42 ms | 0.2 s |
| One person | 0.85–2.3 s | 30 ms | 0.2 s |
| Search with an uploaded 12 MP photo | 1.6 s, then 2.0 s | 1.5 s, then 0.8 s | 2 s |
| Memory, helpers included | 412 MB | 197–216 MB | 300 MB |
| Longest pause while faces were found | | 6 ms | 50 ms |
| Photos per hour, previews and faces | | about 2,400 | |

**What it means in time on a PC this slow:** 4,000 photos take about 2 hours, 100,000 photos
about 2 days, and 500,000 photos about 9 days of running. Basira can be used, and everything
already done searched, the whole time. A real PC with 4 cores should be about 3 times faster.

**Not met on this machine:** the People page and opening a person when the library holds a
million faces (1–2.3 s instead of 0.2 s), and memory with a million faces open (412 MB).
With a few thousand photos everything is well within the limits. The run on a team Windows PC
decides whether very large libraries need more work.

## Not measured yet

- The match levels on the user's own photos (Task 12): waiting for the accuracy report.
- Windows: nothing has run on Windows yet.
