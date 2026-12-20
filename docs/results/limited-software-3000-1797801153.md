# Speed test: FAIL

- Processor: 
- Cores the test may use: 1
- Memory: 8.3 GB
- System: Linux (Debian GNU/Linux 13)
- Drawing method: winit-software
- Library: 500000 files, 1000000 faces (made up)
- Pictures drawn: this drawing method does not report it
- Worst pauses: 449 ms at 31.6 s, 261 ms at 34.0 s, 254 ms at 33.7 s, 198 ms at 32.3 s, 174 ms at 33.2 s, 169 ms at 34.2 s
- Screen picture: ./docs/results/screen-limited-software-3000.png

| Test | Result | Limit | |
|---|---|---|---|
| Getting search ready after opening | 3843.6 ms | no limit |  |
| Search by name, slowest of 200 | 14.1 ms | 200 ms | pass |
| Search text inside photos, slowest of 200 | 8.6 ms | 200 ms | pass |
| Search by date, slowest of 200 | 4.4 ms | 200 ms | pass |
| Search 1 million faces, slowest of 200 | 41.3 ms | 200 ms | pass |
| Loading 1 million faces from disk | 2225.7 ms | no limit |  |
| Loading the face AI | 2862.2 ms | no limit |  |
| Search with an uploaded 12 MP photo | 1989.6 ms | 2000 ms | pass |
| Looking for text in a photo | 471.8 ms | no limit |  |
| Reading one line of English | 41.4 ms | no limit |  |
| Reading one line of Arabic | 44.5 ms | no limit |  |
| Place and similar picture fingerprint | 144.7 ms | no limit |  |
| Opening and shrinking a 12 MP photo | 691.5 ms | no limit |  |
| First scan, all AI, 2 faces per photo | 2392.2 photos per hour | no limit |  |
| Window ready | 547.3 ms | 2000 ms | pass |
| Longest pause just after opening | 10.5 ms | 50 ms | pass |
| Longest pause, scrolling event rows | 149.6 ms | 50 ms | **FAIL** |
| Longest pause, scrolling 20,000 photos | 118.7 ms | 50 ms | **FAIL** |
| Longest pause, changing window size | 448.8 ms | 50 ms | **FAIL** |
| Longest pause, jumping on the timeline | 260.7 ms | 50 ms | **FAIL** |
| Pauses over 50 ms | 34.0 in 41 s | no limit |  |
| Most memory used | 242.5 MB | 300 MB | pass |
