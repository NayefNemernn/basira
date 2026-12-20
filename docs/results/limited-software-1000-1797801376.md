# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 850 ms at 19.9 s, 639 ms at 34.0 s, 516 ms at 16.5 s, 329 ms at 31.4 s, 265 ms at 6.7 s, 224 ms at 38.4 s
- Screen picture: ./docs/results/screen-limited-software-1000.png

| Test | Result | Limit | |
|---|---|---|---|
| Getting search ready after opening | 29885.9 ms | no limit |  |
| Search by name, slowest of 200 | 350.1 ms | 200 ms | **FAIL** |
| Search text inside photos, slowest of 200 | 164.3 ms | 200 ms | pass |
| Search by date, slowest of 200 | 23.4 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 1120.6 ms | 200 ms | **FAIL** |
| Loading 1 million faces from disk | 29625.0 ms | no limit |  |
| Loading the face AI | 8024.3 ms | no limit |  |
| Search with an uploaded 12 MP photo | 11169.4 ms | 2000 ms | **FAIL** |
| Looking for text in a photo | 1404.7 ms | no limit |  |
| Reading one line of English | 128.9 ms | no limit |  |
| Reading one line of Arabic | 144.6 ms | no limit |  |
| Place and similar picture fingerprint | 629.5 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 2539.3 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 503.4 photos per hour | no limit |  |
| Window ready | 8950.3 ms | 2000 ms | **FAIL** |
| Longest pause just after opening | 35.2 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 264.8 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 849.9 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 329.1 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 638.9 ms | 50 ms | **FAIL** |
| Pauses over 50 ms | 146.0 in 41 s | no limit |  |
| Most memory used | 0.0 MB | 300 MB | pass |
