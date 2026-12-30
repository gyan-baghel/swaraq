#!/bin/sh
# Regenerate cargo-sources.json from Cargo.lock. Run it again whenever Cargo.lock changes.
#
# Uses flatpak-builder-tools' flatpak-cargo-generator.py, pinned to a commit. Needs python3 with the
# `aiohttp` and `tomlkit` packages (pip install aiohttp tomlkit).
set -eu
cd "$(dirname "$0")"
commit=${GENERATOR_COMMIT:-9d86d336a39b9af38b86f114b6ce5820fe260f91}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
curl -fsSL "https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$commit/cargo/flatpak-cargo-generator.py" \
    -o "$tmp/flatpak-cargo-generator.py"
python3 "$tmp/flatpak-cargo-generator.py" ../../../Cargo.lock -o cargo-sources.json
echo "wrote cargo-sources.json ($(grep -c '"type": "archive"' cargo-sources.json) crates)"
