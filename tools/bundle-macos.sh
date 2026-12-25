#!/bin/sh
# Build a release PGM Pilot.app (with its icon) in target/release, unsigned.
#   tools/bundle-macos.sh              Apple silicon
#   tools/bundle-macos.sh --universal  Apple silicon and Intel in one app
#                                      (needs: rustup target add x86_64-apple-darwin)
set -eu
cd "$(dirname "$0")/.."
universal=no
[ "${1:-}" = "--universal" ] && universal=yes

app="target/release/PGM Pilot.app"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/pgm-pilot/Cargo.toml | head -1)
if [ "$universal" = yes ]; then
  cargo build --release -p pgm-pilot --target aarch64-apple-darwin
  cargo build --release -p pgm-pilot --target x86_64-apple-darwin
  bin=target/release/pgm-pilot-universal
  lipo -create -output "$bin" target/aarch64-apple-darwin/release/pgm-pilot target/x86_64-apple-darwin/release/pgm-pilot
else
  cargo build --release -p pgm-pilot
  bin=target/release/pgm-pilot
fi
rm -rf "$app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin" "$app/Contents/MacOS/pgm-pilot"
cp "crates/pgm-pilot/assets/icon/PGM Pilot.icns" "$app/Contents/Resources/PGM Pilot.icns"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleName</key><string>PGM Pilot</string>
  <key>CFBundleDisplayName</key><string>PGM Pilot</string>
  <key>CFBundleIdentifier</key><string>com.samuelroach.pgm-pilot</string>
  <key>CFBundleExecutable</key><string>pgm-pilot</string>
  <key>CFBundleIconFile</key><string>PGM Pilot</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
  <key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
  <key>LSMinimumSystemVersion</key><string>11.0</string>
  <key>NSHighResolutionCapable</key><true/>
  <key>NSHumanReadableCopyright</key><string>MIT or Apache-2.0</string>
</dict>
</plist>
PLIST
echo "$app"
