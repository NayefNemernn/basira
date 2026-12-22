#!/bin/bash
# Downloads the offline AI files into vendor/. Run by developers only; the app never goes online.
# Usage: tools/fetch.sh [mac|linux-arm|linux-x64|windows]
set -euo pipefail
cd "$(dirname "$0")/.."
system=${1:-mac}
case $system in
  mac) archive=onnxruntime-osx-arm64-1.31.0.tgz ;;
  linux-arm) archive=onnxruntime-linux-aarch64-1.31.0.tgz ;;
  linux-x64) archive=onnxruntime-linux-x64-1.31.0.tgz ;;
  windows) archive=onnxruntime-win-x64-1.31.0.zip ;;
  *) echo "Unknown system: $system"; exit 2 ;;
esac

sum() { if command -v sha256sum >/dev/null; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

# get <address> <file>: skips files already here, and stops if the contents are not exactly as expected.
get() {
  local name want; name=$(basename "$2")
  want=$(awk -v n="$name" '$2 == n { print $1 }' tools/checksums.txt)
  [ -n "$want" ] || { echo "No checksum listed for $name"; exit 1; }
  if [ ! -f "$2" ]; then
    echo "Downloading $name"
    curl --proto '=https' -fL --retry 3 -sS "$1" -o "$2.part"
    [ "$(sum "$2.part")" = "$want" ] || { rm -f "$2.part"; echo "Checksum differs for $name"; exit 1; }
    mv "$2.part" "$2"
  fi
  [ "$(sum "$2")" = "$want" ] || { echo "Checksum differs for $name"; exit 1; }
}

mkdir -p vendor/models "vendor/runtime/$system" vendor/archives
zoo=https://media.githubusercontent.com/media/opencv/opencv_zoo/48b10fa505aeb51fbd127fc60a5c660040e823b7/models
ocr=https://www.modelscope.cn/models/RapidAI/RapidOCR/resolve/v3.10.0/onnx/PP-OCRv5
dino=https://huggingface.co/onnx-community/dinov2-small/resolve/8b1f705a3a7f6f062f6bdd21986c1583d3ef105d/onnx
get $zoo/face_detection_yunet/face_detection_yunet_2026may.onnx vendor/models/yunet.onnx
get $zoo/face_recognition_sface/face_recognition_sface_2021dec.onnx vendor/models/sface.onnx
# The face matcher is made for Basira and kept in the project (see docs/ai-files.md).
cp models/edgeface.onnx vendor/models/edgeface.onnx
[ "$(sum vendor/models/edgeface.onnx)" = "$(awk '$2 == "edgeface.onnx" { print $1 }' tools/checksums.txt)" ] || { echo "Checksum differs for edgeface.onnx"; exit 1; }
get $ocr/det/ch_PP-OCRv5_det_mobile.onnx vendor/models/text_detect.onnx
get $ocr/rec/en_PP-OCRv5_rec_mobile.onnx vendor/models/text_english.onnx
get $ocr/rec/arabic_PP-OCRv5_rec_mobile.onnx vendor/models/text_arabic.onnx
get $dino/model_int8.onnx vendor/models/place.onnx
# Photos of astronauts for the automatic face tests: NASA pictures, public domain.
mkdir -p vendor/test-faces
nasa=https://images-assets.nasa.gov/image
get $nasa/S99-00858/S99-00858~medium.jpg vendor/test-faces/a1.jpg       # 1998
get $nasa/KSC-03pd2989/KSC-03pd2989~medium.jpg vendor/test-faces/a2.jpg # the same person, 2003
get $nasa/JSC2001-03044/JSC2001-03044~medium.jpg vendor/test-faces/b1.jpg # another person
get $nasa/iss075-s-002/iss075-s-002~large.jpg vendor/test-faces/crew.jpg # 7 people
get https://github.com/microsoft/onnxruntime/releases/download/v1.31.0/$archive vendor/archives/$archive

# Only the library itself is needed, under one name per system.
tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
case $archive in *.zip) unzip -q "vendor/archives/$archive" -d "$tmp" ;; *) tar xzf "vendor/archives/$archive" -C "$tmp" ;; esac
case $system in
  mac) cp -L "$tmp"/*/lib/libonnxruntime.dylib "vendor/runtime/$system/" ;;
  windows) cp "$tmp"/*/lib/*.dll "vendor/runtime/$system/" ;;
  *) cp -L "$tmp"/*/lib/libonnxruntime.so "vendor/runtime/$system/" ;;
esac
echo "Ready: vendor/models and vendor/runtime/$system"
