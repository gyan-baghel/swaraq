#!/bin/sh
# Wrap the vanuku-dictate binary in a minimal "Vanuku Dictate.app" so macOS has something to attach the
# Microphone, Accessibility and Input Monitoring permissions to, and so the app can be started from
# Finder or at login.
#
#   packaging/macos/build-app.sh [BINARY] [OUTPUT_DIR]
#
#   BINARY      the release binary (default: target/release/vanuku-dictate)
#   OUTPUT_DIR  where "Vanuku Dictate.app" is written (default: target/Vanuku-Dictate)
#
# Run on a Mac. UNTESTED: this script has never been run on a Mac (it was written on Linux). It
# ad-hoc signs the bundle (no Apple Developer account involved), so the result is NOT notarized:
# see README.md for what that means for people you give it to.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
binary=${1:-target/release/vanuku-dictate}
out=${2:-target/Vanuku-Dictate}
app="$out/Vanuku Dictate.app"

[ -x "$binary" ] || { echo "error: $binary not found or not executable (run cargo build --release first)" >&2; exit 1; }

# The version comes from Cargo.toml, so the bundle and the binary agree.
version=$(sed -n 's/^version *= *"\(.*\)"/\1/p' "$here/../../Cargo.toml" | head -n 1)
[ -n "$version" ] || { echo "error: could not read the version from Cargo.toml" >&2; exit 1; }

rm -rf "$app"
mkdir -p "$app/Contents/MacOS"
cp "$binary" "$app/Contents/MacOS/vanuku-dictate"
sed "s/@VERSION@/$version/g" "$here/Info.plist.in" > "$app/Contents/Info.plist"

# Check the plist is well formed (plutil ships with macOS).
if command -v plutil >/dev/null 2>&1; then
    plutil -lint "$app/Contents/Info.plist" >/dev/null
fi

# An ad-hoc signature ("-") gives the bundle a stable identity for the permission prompts. Without a
# signature, Apple Silicon refuses to run the binary at all.
if command -v codesign >/dev/null 2>&1; then
    codesign --force --deep --sign - "$app"
else
    echo "warning: codesign not found; the app will not run on Apple Silicon unsigned" >&2
fi

echo "Built $app (version $version)"
echo "Start it with:  open \"$app\"    (it runs 'vanuku-dictate run' with no arguments)"
