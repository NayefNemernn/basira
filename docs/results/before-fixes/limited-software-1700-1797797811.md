# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 269 ms at 31.3 s, 241 ms at 34.2 s, 221 ms at 33.9 s, 124 ms at 2.6 s, 110 ms at 14.7 s, 106 ms at 2.5 s
- Screen picture: ./docs/results/screen-limited-software-1700.png

| Test | Result | Limit | |
|---|---|---|---|
| Search by name, slowest of 200 | 427.0 ms | 200 ms | **FAIL** |
| Search text inside photos, slowest of 200 | 72.0 ms | 200 ms | pass |
| Search by date, slowest of 200 | 8.9 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 51.9 ms | 200 ms | pass |
| Loading the face AI | 8645.2 ms | no limit |  |
| Search with an uploaded 12 MP photo | 6934.3 ms | 2000 ms | **FAIL** |
| Looking for text in a photo | 2499.3 ms | no limit |  |
| Reading one line of English | 74.2 ms | no limit |  |
| Reading one line of Arabic | 75.9 ms | no limit |  |
| Place and similar picture fingerprint | 340.6 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 1203.7 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 747.3 photos per hour | no limit |  |
| Window ready | 1460.7 ms | 2000 ms | pass |
| Longest pause just after opening | 11.1 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 124.0 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 87.1 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 268.6 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 240.6 ms | 50 ms | **FAIL** |
| Pauses over 50 ms | 17.0 in 41 s | no limit |  |
| Most memory used | 223.7 MB | 300 MB | pass |
