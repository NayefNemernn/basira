# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-skia-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 518 ms at 34.5 s, 500 ms at 31.6 s, 480 ms at 40.2 s, 480 ms at 20.9 s, 424 ms at 38.4 s, 345 ms at 1.7 s
- Screen picture: ./docs/results/screen-limited-skia-software-1700.png

| Test | Result | Limit | |
|---|---|---|---|
| Search by name, slowest of 200 | 584.8 ms | 200 ms | **FAIL** |
| Search text inside photos, slowest of 200 | 34.4 ms | 200 ms | pass |
| Search by date, slowest of 200 | 11.4 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 1105.5 ms | 200 ms | **FAIL** |
| Loading the face AI | 9959.4 ms | no limit |  |
| Search with an uploaded 12 MP photo | 2281.0 ms | 2000 ms | **FAIL** |
| Looking for text in a photo | 1324.0 ms | no limit |  |
| Reading one line of English | 91.0 ms | no limit |  |
| Reading one line of Arabic | 74.5 ms | no limit |  |
| Place and similar picture fingerprint | 240.9 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 1064.2 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 1239.2 photos per hour | no limit |  |
| Window ready | 1041.0 ms | 2000 ms | pass |
| Longest pause just after opening | 11.3 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 345.2 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 479.8 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 500.1 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 518.4 ms | 50 ms | **FAIL** |
| Pauses over 50 ms | 132.0 in 41 s | no limit |  |
| Most memory used | 239.6 MB | 300 MB | pass |
