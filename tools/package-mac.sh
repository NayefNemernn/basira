#!/bin/bash
# Builds target/package/Basira.app for trying the app on this Mac. It is not signed for other Macs.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/mf-app/Cargo.toml | head -1)
cargo build --release -p mf-app
app=target/package/Basira.app/Contents
mkdir -p "$app/MacOS/ai"
cp target/release/basira "$app/MacOS/Basira"
cp vendor/runtime/mac/libonnxruntime.dylib vendor/models/yunet.onnx vendor/models/edgeface.onnx "$app/MacOS/ai/"
{ echo "Licences of the AI files in this folder. See docs/ai-files.md in the Basira project."
  for f in yunet edgeface onnxruntime noble-ciphers; do printf '\n\n======== %s ========\n\n' "$f"; cat "docs/licences/$f.txt"; done; } > "$app/MacOS/ai/Licences.txt"
cat > "$app/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleName</key><string>Basira</string>
  <key>CFBundleIdentifier</key><string>app.basira</string>
  <key>CFBundleExecutable</key><string>Basira</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>${version:-0.1.0}</string>
  <key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
echo "Ready: target/package/Basira.app"
