# Face accuracy: measured, and the matcher changed

## The user's report with SFace (22 December 2026)

Numbers only, from 9 people the user confirmed in their own library (3,992 photos, 27,996 faces,
3,429 faces confirmed; 1,238 pairs of one person and 3,805,629 pairs of two people):

| Level | Same-person pairs found | Two-people pairs passed |
|---|---|---|
| Strong 0.450 (then in use) | 48.8% | 0.174% |
| Possible 0.363 (then in use) | 65.0% | 1.95% |
| Strong 0.544 (1 in 10,000 wrong) | 31.1% | 0.0096% |
| Possible 0.468 (1 in 1,000 wrong) | 45.6% | 0.098% |

Plan 3's rule was at least 70% found at Strong and 85% at Possible. SFace failed it clearly: the
photos are of soldiers in helmets, berets and sunglasses, often from the side, and SFace was made
for open faces. These shares count single pairs of photos; a person page finds more, because faces
are linked through one another, but too many were missed and too many strangers mixed in.

## Other matchers tried (23 December 2026)

Compared with `mf-speedtest compare-folder` on the public "Labeled Faces in the Wild" photos (10,120
faces of 3,352 people, 112,929 same-person and 4,477,905 two-people pairs). Same face finder and the
same lining up of the face for all; time per face on the test Mac under load.

| Matcher | Found, 1 in 10,000 wrong | 1 in 1,000 | Time per face | File |
|---|---|---|---|---|
| SFace (in use until now) | 99.0% | 99.7% | 13 ms | 37 MB |
| EdgeFace base | 99.8% | 99.9% | 14 ms | 73 MB |
| EdgeFace small | 99.8% | 99.9% | 9 ms | 15 MB |
| AuraFace | 97.8% | 99.3% | 35 ms | 261 MB |

Comparing each face with its mirror image changed almost nothing, so it is not used. These photos
are easy; what counts is the misses: EdgeFace misses about one fifth as many pairs as SFace.

EdgeFace gives 512 numbers; Basira keeps 128 per face so that a million faces fit in 128 MB. The
512 are reduced to 128 by principal components worked out from half of the LFW people, and tested
on the other half (1,676 people, 32,101 and 4,485,026 pairs):

| Matcher | Found, 1 in 10,000 wrong | 1 in 1,000 |
|---|---|---|
| SFace | 98.8% | 99.5% |
| EdgeFace base, 512 numbers | 99.6% | 99.7% |
| EdgeFace base, 128 numbers (now in Basira) | 99.5% | 99.7% |

## What Basira does now

- `edgeface.onnx` (EdgeFace base, reduced to 128 numbers) replaces `sface.onnx`. See
  `docs/ai-files.md` for its source and licence (non-commercial use only).
- A library made with SFace gives every face a new fingerprint on its next scan. Names,
  corrections and confirmed faces stay: each face keeps its id, found again by its place in the
  photo. Searches use only faces with new fingerprints until all are done; then the unsure faces
  are grouped again.
- Starting levels: Strong 0.46, Possible 0.40, never below 0.30. On LFW 1 in 10,000 pairs of two
  people score 0.363 or more; the user's photos scored higher with SFace than LFW did, so the
  starting levels are set higher.
- Each library then tunes its own levels from the people the user confirms (at least 300
  same-person and 20,000 two-people pairs), at 1 in 10,000 wrong for Strong and 1 in 1,000 for
  Possible. They are worked out again only when more faces are confirmed, and a change of less
  than 0.01 is left alone, since each change groups the unsure faces again.

## Still to measure

The real test is the user's own photos. With their library unlocked, either:

- Basira: Scan details → Save accuracy report, after the new fingerprints are made; or
- Terminal, in the project folder:
  `target/release/mf-speedtest compare-models target/compare-models`
  (asks for the password, reads a copy of the library, and writes "Basira model comparison.txt" on
  the Desktop: numbers only).
