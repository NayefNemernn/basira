#!/bin/bash
# Builds the Windows copy of the speed test and zips it with everything it needs.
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
