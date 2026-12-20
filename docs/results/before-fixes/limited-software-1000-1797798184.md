# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 2221 ms at 33.3 s, 1856 ms at 3.5 s, 980 ms at 34.6 s, 654 ms at 1.7 s, 422 ms at 4.2 s, 396 ms at 26.7 s
- Screen picture: ./docs/results/screen-limited-software-1000.png

| Test | Result | Limit | |
|---|---|---|---|
| Search by name, slowest of 200 | 519.3 ms | 200 ms | **FAIL** |
| Search text inside photos, slowest of 200 | 210.9 ms | 200 ms | **FAIL** |
| Search by date, slowest of 200 | 8.8 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 1030.6 ms | 200 ms | **FAIL** |
| Loading the face AI | 19295.4 ms | no limit |  |
| Search with an uploaded 12 MP photo | 16008.1 ms | 2000 ms | **FAIL** |
| Looking for text in a photo | 2209.2 ms | no limit |  |
| Reading one line of English | 161.6 ms | no limit |  |
| Reading one line of Arabic | 124.2 ms | no limit |  |
| Place and similar picture fingerprint | 658.7 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 5029.5 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 421.2 photos per hour | no limit |  |
| Window ready | 5799.6 ms | 2000 ms | **FAIL** |
| Longest pause just after opening | 29.1 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 1855.6 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 396.4 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 2220.6 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 980.1 ms | 50 ms | **FAIL** |
| Pauses over 50 ms | 137.0 in 41 s | no limit |  |
| Most memory used | 223.4 MB | 300 MB | pass |
