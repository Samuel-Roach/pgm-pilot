#!/bin/sh
# Rebuild the app icon files from crates/pgm-pilot/assets/icon/icon.svg.
set -eu
cd "$(dirname "$0")/.."
set_dir="target/pgm-pilot.iconset"
rm -rf "$set_dir"
cargo run -q -p pgm-pilot --example render_icon -- "$set_dir"
iconutil -c icns "$set_dir" -o "crates/pgm-pilot/assets/icon/PGM Pilot.icns"
echo "wrote crates/pgm-pilot/assets/icon/{icon-512.png,PGM Pilot.icns}"
