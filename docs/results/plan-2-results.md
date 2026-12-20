# Plan 2 results: scan and browse

Measured on 21 December 2026 with release builds and a made-up library of 500,000 files.
The app's own measuring (`MF_MEASURE=1`) records a beat every 5 ms on the display thread;
a gap in the beat is a pause the person would feel.

## Listing a large drive (`mf-speedtest scan-test`)

500,000 empty files in 500 folders, listed into a new encrypted library, on this Mac.

| Check | Result | Limit |
|---|---|---|
| Listing 500,000 files | 6.4 s | 300 s |
| Most memory used while listing | 39 MB | 700 MB |

The files had just been made, so the Mac had their folder details in memory. A cold external
USB drive will be slower; the limit leaves a wide margin for that.

## The app on this Mac (Apple processor, software drawing, full-screen window)

| Check | Result | Limit |
|---|---|---|
| Opening the library after the password | 75–82 ms | 2000 ms |
| Longest pause in the first second after opening | 14–16 ms (51 ms once) | 50 ms |
| Longest pause, scrolling rows for 12 s | 32 ms | 50 ms |
| Pauses over 50 ms while scrolling rows | 0 | |
| Longest pause, scrolling rows during a scan of 2,000 photos | 30 ms | 50 ms |
| Last page of an event with 100,000 files | under 16 ms | |
| Name search, key press to results ("drill", "parade 2019", "تخريج") | 189–211 ms | |
| The search itself, without the 150 ms typing wait | 39–61 ms | 200 ms |
| Most memory used | 196–223 MB, 278 MB during a scan | 300 MB |

The single 51 ms pause came on the first opening straight after the 345 MB library file was
copied, before the Mac had it in memory. Three later openings stayed at 14–16 ms.
A search result includes 150 ms of waiting on purpose, so the app does not search after
every letter while someone is still typing.

## The app on the slowed Linux machine (2 cores at 0.34 of their speed, 4 GB, no graphics card)

Plan 1 showed this machine's pause numbers are not a fair picture of a real PC, so only
opening, search and memory count here.

| Check | Result | Limit |
|---|---|---|
| Opening the library after the password | 715 ms | 2000 ms |
| Name search, key press to results | 234–476 ms | |
| The search itself, without the 150 ms typing wait | 84–326 ms | 200 ms |
| Most memory used | 62 MB | 300 MB |
| Longest pause in the first second after opening (for information) | 345 ms | |

## What this means

Every target is met on the Mac. On the slowed machine opening and memory are well within
their limits, but **name search is not**: two of three searches took 180–330 ms against the
0.2 s target. Plan 1 found the slowed machine's shared processor time makes it look worse than a
real old PC, so the Windows run on a team PC decides whether search needs more work.
Memory during a scan (278 MB) is close to its 300 MB limit and should be watched. The Windows app has been built
(`Media-Finder.zip`, 15 MB, `Media Finder.exe` inside) but has not yet been run on a Windows PC.
That run, on the slowest team PC, is the next real test.
