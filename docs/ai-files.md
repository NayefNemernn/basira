# The AI files in Basira

Basira works fully offline. These files come with it, in the folder `ai`, and do the work of
finding and comparing faces. Basira checks each one when it starts and does not use a file that
was changed.

| File | What it does | Made by | Version | Licence |
|---|---|---|---|---|
| `yunet.onnx` | Finds faces in a photo | Wei Wu, Hanyang Peng and Shiqi Yu (Southern University of Science and Technology, China); published by OpenCV | May 2026 | MIT |
| `edgeface.onnx` | Turns a face into 128 numbers that can be compared | Anjith George and others (Idiap Research Institute, Switzerland), changed for Basira (see below) | EdgeFace base, 2024 | CC BY-NC-SA 4.0: not for commercial use |
| `onnxruntime.dll` (Windows), `libonnxruntime.dylib` (Mac), `libonnxruntime.so` (Linux) | Runs the two files above | Microsoft | 1.31.0 | MIT |

Inside Basira itself, the page shown on a phone for **Send** contains `noble-ciphers.js`
(noble-ciphers 2.0.1 by Paul Miller, MIT, unchanged from
https://github.com/paulmillr/noble-ciphers/releases/tag/2.0.1, SHA-256
`254c2bd211ee19daa8a4338c9a38ac34fa92df88b83719daf7f4fc6a22ebe578`). It unlocks the files on the
phone. It is not AI.

Sources:

- https://github.com/opencv/opencv_zoo, folder `models/face_detection_yunet`, at
  48b10fa505aeb51fbd127fc60a5c660040e823b7
- https://github.com/otroshi/edgeface, `checkpoints/edgeface_base.pt`. Basira's file is made from it
  by `tools/edgeface/to_onnx.py` and `tools/edgeface/squeeze.py`, and is kept in the project as
  `models/edgeface.onnx`.
- https://github.com/microsoft/onnxruntime/releases/tag/v1.31.0

None of them can use the network by itself: they are only given pixels. Basira never uses the
internet. It talks to a phone only while you show a QR code, and that code is in one separate
part (`mf-send`) that the AI files never touch. They make mistakes, so Basira calls every result a match, never a certainty.

## Checksums (SHA-256)

| File | Checksum |
|---|---|
| `yunet.onnx` | `ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0` |
| `edgeface.onnx` | `38ce5ad197fd401732989b2236175e12dd2e508df712c11083c597e9fdc9c123` |
| `windows/onnxruntime.dll` | `0c42dc4e278f0968fdf9ebf1b1e54a74c657a9942e70803e453c91993451cf4c` |
| `mac/libonnxruntime.dylib` | `83973572676032b4ba9418afed0b51f45599d35bb4e4628ca8ae1954c8362e31` |
| `linux-x64/libonnxruntime.so` | `469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e` |
| `linux-arm/libonnxruntime.so` | `595c7f7a6775f5c7b3d567c3ed94c04f722092575abcc092560f5208a54daf99` |

The licences follow in the package's `ai/Licences.txt`; in the project they are in
`docs/licences`.

## Why EdgeFace replaced SFace (December 2026)

On the user's own photos SFace told people apart poorly: helmets, sunglasses, berets and side
views. On 10,120 public face photos ("Labeled Faces in the Wild"), with wrong matches held to 1 in
10,000, SFace missed 1.2% of the pairs of one person and the reduced EdgeFace 0.5% (people not
used to make the reduction). EdgeFace takes about as long per face as SFace on the test Mac.
AuraFace (Apache 2.0) was also tried: it missed more on these photos and its 261 MB file would be
held by every helper, too much memory for older computers.

**Licence to check:** EdgeFace's checkpoints are for non-commercial use only. Using Basira inside
a unit, with nothing sold, is non-commercial use, but the team should confirm this. The makers do
not say which photos the model was trained on; some public face collections are for research only.
