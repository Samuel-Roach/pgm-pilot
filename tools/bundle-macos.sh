#!/bin/sh
# Build a release PGM Pilot.app (with its icon) in target/release.
set -eu
cd "$(dirname "$0")/.."
cargo build --release -p pgm-pilot
app="target/release/PGM Pilot.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/pgm-pilot/Cargo.toml | head -1)
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp target/release/pgm-pilot "$app/Contents/MacOS/pgm-pilot"
cp "crates/pgm-pilot/assets/icon/PGM Pilot.icns" "$app/Contents/Resources/PGM Pilot.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>PGM Pilot</string>
  <key>CFBundleDisplayName</key><string>PGM Pilot</string>
  <key>CFBundleIdentifier</key><string>dev.pgm-pilot.app</string>
  <key>CFBundleExecutable</key><string>pgm-pilot</string>
  <key>CFBundleIconFile</key><string>PGM Pilot</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
PLIST
echo "$app"
