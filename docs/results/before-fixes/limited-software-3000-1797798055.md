# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 233 ms at 31.3 s, 201 ms at 34.0 s, 177 ms at 31.5 s, 104 ms at 9.1 s, 59 ms at 16.1 s, 46 ms at 15.6 s
- Screen picture: ./docs/results/screen-limited-software-3000.png

| Test | Result | Limit | |
|---|---|---|---|
| Search by name, slowest of 200 | 218.1 ms | 200 ms | **FAIL** |
| Search text inside photos, slowest of 200 | 52.4 ms | 200 ms | pass |
| Search by date, slowest of 200 | 17.4 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 360.0 ms | 200 ms | **FAIL** |
| Loading the face AI | 6312.1 ms | no limit |  |
| Search with an uploaded 12 MP photo | 3725.0 ms | 2000 ms | **FAIL** |
| Looking for text in a photo | 1079.7 ms | no limit |  |
| Reading one line of English | 37.9 ms | no limit |  |
| Reading one line of Arabic | 44.4 ms | no limit |  |
| Place and similar picture fingerprint | 110.3 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 1283.6 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 1298.8 photos per hour | no limit |  |
| Window ready | 649.5 ms | 2000 ms | pass |
| Longest pause just after opening | 11.2 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 104.2 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 59.3 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 233.0 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 19.6 ms | 50 ms | pass |
| Pauses over 50 ms | 5.0 in 41 s | no limit |  |
| Most memory used | 219.9 MB | 300 MB | pass |
