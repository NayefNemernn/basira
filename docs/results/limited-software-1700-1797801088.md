# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 213 ms at 33.7 s, 171 ms at 4.4 s, 162 ms at 31.5 s, 141 ms at 34.0 s, 129 ms at 31.3 s, 124 ms at 32.0 s
- Screen picture: ./docs/results/screen-limited-software-1700.png

| Test | Result | Limit | |
|---|---|---|---|
| Getting search ready after opening | 2105.8 ms | no limit |  |
| Search by name, slowest of 200 | 189.8 ms | 200 ms | pass |
| Search text inside photos, slowest of 200 | 349.9 ms | 200 ms | **FAIL** |
| Search by date, slowest of 200 | 17.2 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 55.6 ms | 200 ms | pass |
| Loading 1 million faces from disk | 7315.9 ms | no limit |  |
| Loading the face AI | 5154.9 ms | no limit |  |
| Search with an uploaded 12 MP photo | 4216.4 ms | 2000 ms | **FAIL** |
| Looking for text in a photo | 3389.7 ms | no limit |  |
| Reading one line of English | 109.1 ms | no limit |  |
| Reading one line of Arabic | 86.0 ms | no limit |  |
| Place and similar picture fingerprint | 316.3 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 639.8 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 650.2 photos per hour | no limit |  |
| Window ready | 1520.8 ms | 2000 ms | pass |
| Longest pause just after opening | 19.3 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 170.6 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 70.6 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 213.3 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 118.1 ms | 50 ms | **FAIL** |
| Pauses over 50 ms | 37.0 in 41 s | no limit |  |
| Most memory used | 240.9 MB | 300 MB | pass |
