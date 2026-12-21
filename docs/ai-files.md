# The AI files in Basira

Basira works fully offline. These files come with it, in the folder `ai`, and do the work of
finding and comparing faces. Basira checks each one when it starts and does not use a file that
was changed.

| File | What it does | Made by | Version | Licence |
|---|---|---|---|---|
| `yunet.onnx` | Finds faces in a photo | Wei Wu, Hanyang Peng and Shiqi Yu (Southern University of Science and Technology, China); published by OpenCV | May 2026 | MIT |
| `sface.onnx` | Turns a face into numbers that can be compared | Yaoyao Zhong and others (Beijing University of Posts and Telecommunications, China); published by OpenCV | December 2021 | Apache 2.0 |
| `onnxruntime.dll` (Windows), `libonnxruntime.dylib` (Mac), `libonnxruntime.so` (Linux) | Runs the two files above | Microsoft | 1.31.0 | MIT |

Sources:

- https://github.com/opencv/opencv_zoo, folders `models/face_detection_yunet` and
  `models/face_recognition_sface`, at 48b10fa505aeb51fbd127fc60a5c660040e823b7
- https://github.com/microsoft/onnxruntime/releases/tag/v1.31.0

None of them can use the network by itself: Basira contains no network code, and only gives
them pixels. They make mistakes, so Basira calls every result a match, never a certainty.

## Checksums (SHA-256)

| File | Checksum |
|---|---|
| `yunet.onnx` | `ebafce4e3c118d6554634be5c27ab333b4c047a9a8c3faf1d7cf93101c22f0f0` |
| `sface.onnx` | `0ba9fbfa01b5270c96627c4ef784da859931e02f04419c829e83484087c34e79` |
| `windows/onnxruntime.dll` | `0c42dc4e278f0968fdf9ebf1b1e54a74c657a9942e70803e453c91993451cf4c` |
| `mac/libonnxruntime.dylib` | `83973572676032b4ba9418afed0b51f45599d35bb4e4628ca8ae1954c8362e31` |
| `linux-x64/libonnxruntime.so` | `469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e` |
| `linux-arm/libonnxruntime.so` | `595c7f7a6775f5c7b3d567c3ed94c04f722092575abcc092560f5208a54daf99` |

The licences follow in the package's `ai/Licences.txt`; in the project they are in
`docs/licences`.
