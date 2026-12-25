#!/bin/sh
# Build, sign, notarize and package PGM Pilot as a .dmg, on this Mac.
#
#   tools/release-macos.sh [--version 1.0.0] [--universal] [--no-notarize]
#
#   --version X.Y.Z  sets the version in crates/pgm-pilot/Cargo.toml first
#                    (the in-app update check compares it with GitHub tags vX.Y.Z)
#   --universal      Apple silicon and Intel in one app
#                    (needs: rustup target add x86_64-apple-darwin)
#   --no-notarize    sign only, for trying the .dmg locally
#
# One-time setup:
#   1. A "Developer ID Application" certificate in your login keychain
#      (Xcode > Settings > Accounts > Manage Certificates).
#   2. The Metal toolchain: xcodebuild -downloadComponent MetalToolchain
#   3. Notarization credentials saved in the keychain, with an app-specific
#      password from account.apple.com:
#        xcrun notarytool store-credentials pgm-pilot --apple-id <you> --team-id <TEAMID>
#
# Environment:
#   PGM_PILOT_SIGN_ID         signing identity (default: your Developer ID Application;
#                             "-" signs ad hoc and skips notarizing, for testing the script)
#   PGM_PILOT_NOTARY_PROFILE  notarytool keychain profile (default: pgm-pilot)
set -eu
cd "$(dirname "$0")/.."

universal=""
notarize=yes
new_version=""
while [ $# -gt 0 ]; do
  case "$1" in
    --version) new_version="$2"; shift 2 ;;
    --universal) universal="--universal"; shift ;;
    --no-notarize) notarize=no; shift ;;
    -h|--help) sed -n '2,26p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) echo "Unknown option: $1 (try --help)" >&2; exit 2 ;;
  esac
done

step() { printf '\n\033[1m%s\033[0m\n' "$*"; }
fail() { printf '\033[31m%s\033[0m\n' "$*" >&2; exit 1; }

# --- Checks, before the long build -------------------------------------------
step "Checking"
if [ -n "$new_version" ]; then
  echo "$new_version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' || fail "Version should look like 1.0.0 or 1.0.0-beta.1"
  sed -i '' "1,/^version = /s/^version = \".*\"/version = \"$new_version\"/" crates/pgm-pilot/Cargo.toml
fi
version=$(sed -n 's/^version = "\(.*\)"/\1/p' crates/pgm-pilot/Cargo.toml | head -1)
echo "Version $version"

if [ -n "$(git status --porcelain)" ]; then
  echo "Note: the working tree has uncommitted changes; the build will include them."
fi
if git rev-parse -q --verify "refs/tags/v$version" >/dev/null; then
  echo "Note: tag v$version already exists."
fi

xcrun -f metal >/dev/null 2>&1 || fail "The Metal toolchain is missing: xcodebuild -downloadComponent MetalToolchain"
if [ -n "$universal" ]; then
  rustup target list --installed | grep -q x86_64-apple-darwin || fail "Intel builds need: rustup target add x86_64-apple-darwin"
fi

sign_id="${PGM_PILOT_SIGN_ID:-}"
if [ -z "$sign_id" ]; then
  sign_id=$(security find-identity -v -p codesigning | sed -n 's/.*"\(Developer ID Application: [^"]*\)".*/\1/p' | head -1)
  [ -n "$sign_id" ] || fail "No Developer ID Application certificate found in the keychain"
fi
if [ "$sign_id" = "-" ]; then
  echo "Signing ad hoc: notarizing is skipped, and other Macs will refuse this build."
  notarize=no
else
  echo "Signing as: $sign_id"
fi

profile="${PGM_PILOT_NOTARY_PROFILE:-pgm-pilot}"
if [ "$notarize" = yes ]; then
  xcrun notarytool history --keychain-profile "$profile" >/dev/null 2>&1 \
    || fail "No notarization credentials under \"$profile\". Run once:
  xcrun notarytool store-credentials $profile --apple-id <you> --team-id <TEAMID>"
  echo "Notarizing with keychain profile \"$profile\""
fi

# --- Build -------------------------------------------------------------------
step "Building"
app=$(tools/bundle-macos.sh $universal | tail -1)
lipo -archs "$app/Contents/MacOS/pgm-pilot"

# --- Sign the app ------------------------------------------------------------
step "Signing the app"
if [ "$sign_id" = "-" ]; then
  codesign --force --options runtime --timestamp=none --sign - "$app"
else
  codesign --force --options runtime --timestamp --sign "$sign_id" "$app"
fi
codesign --verify --strict --verbose=2 "$app"

# --- Package -----------------------------------------------------------------
step "Making the .dmg"
dmg="target/release/PGM-Pilot-$version.dmg"
stage="target/release/dmg"
rm -rf "$stage" "$dmg"
mkdir -p "$stage"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
hdiutil create -volname "PGM Pilot $version" -srcfolder "$stage" -fs HFS+ -format UDZO -ov "$dmg" >/dev/null
rm -rf "$stage"
if [ "$sign_id" = "-" ]; then
  codesign --force --timestamp=none --sign - "$dmg"
else
  codesign --force --timestamp --sign "$sign_id" "$dmg"
fi

# --- Notarize ----------------------------------------------------------------
if [ "$notarize" = yes ]; then
  step "Notarizing (usually a few minutes)"
  log="target/release/notarize-$version.log"
  xcrun notarytool submit "$dmg" --keychain-profile "$profile" --wait 2>&1 | tee "$log"
  if ! grep -q "status: Accepted" "$log"; then
    id=$(sed -n 's/^ *id: \(.*\)$/\1/p' "$log" | head -1)
    [ -n "$id" ] && xcrun notarytool log "$id" --keychain-profile "$profile" || true
    fail "Apple didn't accept the build; the reasons are above."
  fi
  xcrun stapler staple "$dmg"
  xcrun stapler validate "$dmg"
  step "Checking it as Gatekeeper would"
  spctl --assess --type open --context context:primary-signature --verbose=2 "$dmg"
fi

# --- Done --------------------------------------------------------------------
step "Done"
size=$(du -h "$dmg" | cut -f1 | tr -d ' ')
sum=$(shasum -a 256 "$dmg" | cut -d' ' -f1)
echo "$dmg ($size)"
echo "SHA-256 $sum"
if [ "$notarize" = yes ]; then
  echo
  echo "To publish it (the update check reads the latest release):"
  echo "  git tag v$version && git push origin v$version"
  echo "  gh release create v$version \"$dmg\" --title \"PGM Pilot $version\" --generate-notes"
fi
