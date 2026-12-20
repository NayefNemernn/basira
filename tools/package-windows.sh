#!/bin/bash
# Builds the Windows copies of the app and the speed test and zips each with what it needs.
# Needs cargo-zigbuild, zig, and: rustup target add x86_64-pc-windows-gnu; tools/fetch.sh windows
# Usage: tools/package-windows.sh <drawing method for the test, for example software>
set -euo pipefail
cd "$(dirname "$0")/.."
draw=${1:?Give the drawing method}
cargo zigbuild --release -p mf-speedtest --target x86_64-pc-windows-gnu --no-default-features
out=target/package/Media-Finder-speed-test
rm -rf "$out" "$out.zip"
mkdir -p "$out/vendor/runtime" "$out/assets/brand"
cp target/x86_64-pc-windows-gnu/release/mf-speedtest.exe "$out/"
cp -R vendor/models "$out/vendor/"
cp -R vendor/runtime/windows "$out/vendor/runtime/"
cp assets/brand/eagle.png "$out/assets/brand/"
cp docs/results/how-to-run.md "$out/How to run.txt"
printf '@echo off\r\ncd /d "%%~dp0"\r\nset SLINT_BACKEND=winit-%s\r\nset MF_LABEL=windows-%s\r\nmf-speedtest.exe all\r\necho.\r\npause\r\n' "$draw" "$draw" > "$out/Run speed test.bat"
(cd target/package && zip -qr Media-Finder-speed-test.zip Media-Finder-speed-test)
ls -lh "$out.zip"

# The app: one program, pictures built in. Debug details stripped, so it is a fraction of the size.
CARGO_PROFILE_RELEASE_DEBUG=false CARGO_PROFILE_RELEASE_STRIP=symbols \
  cargo zigbuild --release -p mf-app --target x86_64-pc-windows-gnu --no-default-features --target-dir target/windows-app
app=target/package/Media-Finder
rm -rf "$app" "$app.zip"
mkdir -p "$app"
cp target/windows-app/x86_64-pc-windows-gnu/release/media-finder.exe "$app/Media Finder.exe"
cp docs/how-to-use.md "$app/How to use.txt"
(cd target/package && zip -qr Media-Finder.zip Media-Finder)
ls -lh "$app.zip"
