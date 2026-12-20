# Speed test decision, 20 December 2026

**Outcome: Stop and ask the user.** The targets are met on a modern computer but not on the simulated 2013 laptop, after one round of fixes. The simulation is an estimate. The user said the team has no old PCs, so the deciding result is the Windows test on the slowest team PC. **Windows: not tested.**

## Results

The slowed-down machine is Linux with 2 cores limited to 17% each (the 2013 laptop estimate), 4 GB of memory, no graphics card and no network. "1/3" and "2/3" are 10% and 30% of each core instead of 17%.

| Target | Limit | This Mac (M5) | Slowed, best method | Slowed, 1/3 | Slowed, 2/3 |
|---|---|---|---|---|---|
| Window ready | 2 s | 0.6 s | 1.5 s | 5.8 s | 0.65 s |
| Longest pause while scrolling | 50 ms | 36–104 ms, not caused by the app | 87–124 ms | 400–1,860 ms | 59–104 ms |
| Longest pause, window resized | 50 ms | 50–55 ms | 269 ms | 2,221 ms | 233 ms |
| Search names | 200 ms | 6 ms | 427 ms | 519 ms | 218 ms |
| Search text inside photos | 200 ms | 1.4 ms | 72 ms | 211 ms | 52 ms |
| Search dates | 200 ms | 0.1 ms | 9 ms | 9 ms | 17 ms |
| Search 1 million faces | 200 ms | 3 ms | 52–1,100 ms | 1,031 ms | 360 ms |
| Search with an uploaded photo | 2 s | 0.3 s | 2.3–6.9 s | 16 s | 3.7 s |
| Memory | 300 MB | 315 MB | 224 MB | 223 MB | 220 MB |
| First scan with all AI | — | 5,600 photos/hour | 750–1,260 photos/hour | 420 photos/hour | 1,300 photos/hour |

Full reports are in this folder, named by machine, drawing method and processor share.

**About the slowed-down numbers:** they were measured before the final review. There, the test made its million fake faces while the window was opening, using up the small processor share. The real app reads them from disk instead. That is fixed now, and the Mac's opening time fell from 1.5–2 s to 0.8–1.1 s. The slowed-down figures above are therefore a little too high, but the outcome does not change. The Windows copy has the fix.

## Chosen parts

- **Drawing:** Slint's own software renderer. It needs no graphics card, uses the least memory, opened fastest when slowed, and draws joined Arabic correctly (see `screen-limited-software-1700.png`). FemtoVG is second: 57 pictures per second on the Mac. Skia was slowest when slowed, and on Windows it needs Microsoft's build tools, which need their licence accepted.
- **AI engine:** ONNX Runtime 1.31 with YuNet, SFace, PP-OCRv5 and DINOv2-small (8-bit). All run offline, including from a folder with an Arabic name.

## Known fixes, not yet made

1. **Uploaded photo:** read large JPEGs at 1/4 or 1/8 size while decoding. Opening a 12 MP photo now takes 1.2 s of the 2.3 s.
2. **Faces:** add a quick-lookup index so a search reads part of the million faces, not all of them, in the background.
3. **Scrolling:** redraw only the changed part of the screen, and draw smaller previews on slow machines.
4. **Name search:** the slowest case is the first search, when nothing is in memory yet. Warm the index at start.
5. **AI start:** loading the face AI takes 6–19 s when slowed, so it must load in the background after the window opens.

## Questions for the user

1. Run the Windows test (`Media-Finder-speed-test.zip`) on the slowest team PC and send back the results.
2. If that PC also fails: should we make the five fixes and test again (recommended), or keep the 2013 laptop as the minimum and reduce features on slow machines?
