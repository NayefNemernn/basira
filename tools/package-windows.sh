#!/bin/bash
# Builds the Windows copies of the app and the speed test and zips each with what it needs.
# Needs cargo-zigbuild, zig, and: rustup target add x86_64-pc-windows-gnu; tools/fetch.sh windows
# Usage: tools/package-windows.sh <drawing method for the test, for example software>
set -euo pipefail
cd "$(dirname "$0")/.."
draw=${1:?Give the drawing method}
cargo zigbuild --release -p mf-speedtest --target x86_64-pc-windows-gnu --no-default-features
out=target/package/Basira-speed-test
rm -rf "$out" "$out.zip"
mkdir -p "$out/vendor/runtime" "$out/assets/brand"
cp target/x86_64-pc-windows-gnu/release/mf-speedtest.exe "$out/"
cp -R vendor/models "$out/vendor/"
cp -R vendor/runtime/windows "$out/vendor/runtime/"
cp assets/brand/eagle.png "$out/assets/brand/"
cp docs/results/how-to-run.md "$out/How to run.txt"
printf '@echo off\r\ncd /d "%%~dp0"\r\nset SLINT_BACKEND=winit-%s\r\nset MF_LABEL=windows-%s\r\nmf-speedtest.exe all\r\necho.\r\npause\r\n' "$draw" "$draw" > "$out/Run speed test.bat"
(cd target/package && zip -qr Basira-speed-test.zip Basira-speed-test)
ls -lh "$out.zip"

# The app: one program, pictures built in. Debug details stripped, so it is a fraction of the size.
CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=symbols \
  cargo zigbuild --release -p mf-app --target x86_64-pc-windows-gnu --no-default-features --target-dir target/windows-app
app=target/package/Basira
rm -rf "$app" "$app.zip"
mkdir -p "$app"
cp target/windows-app/x86_64-pc-windows-gnu/release/basira.exe "$app/Basira.exe"
cp docs/how-to-use.md "$app/How to use.txt"
# The face AI, with where it comes from and its licences.
mkdir -p "$app/ai"
cp vendor/runtime/windows/onnxruntime.dll vendor/models/yunet.onnx vendor/models/edgeface.onnx "$app/ai/"
{
  cat docs/ai-files.md
  for f in yunet edgeface onnxruntime noble-ciphers; do printf '\n\n======== %s ========\n\n' "$f"; cat "docs/licences/$f.txt"; done
  printf '\n\n======== Parts used by onnxruntime ========\n\n'
  unzip -p vendor/archives/onnxruntime-win-x64-1.31.0.zip '*/ThirdPartyNotices.txt'
} > "$app/ai/Licences.txt"
for f in onnxruntime.dll yunet.onnx edgeface.onnx; do
  want=$(awk -v n="$f" '$2 == n || $2 == "windows/" n { print $1 }' tools/checksums.txt)
  [ "$(shasum -a 256 "$app/ai/$f" | cut -d" " -f1)" = "$want" ] || { echo "Checksum differs for $f"; exit 1; }
done
(cd target/package && zip -qr Basira.zip Basira)
ls -lh "$app.zip"
