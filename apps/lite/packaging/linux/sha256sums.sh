#!/bin/sh
# Write SHA256SUMS for every release file in a folder (default ./dist).
#   packaging/linux/sha256sums.sh [folder]
set -eu
dir=${1:-dist}
cd "$dir"
set -- *.tar.gz *.deb *.rpm *.AppImage *.zip
files=
for f in "$@"; do [ -f "$f" ] && files="$files $f"; done
[ -n "$files" ] || { echo "sha256sums.sh: no release files in $dir" >&2; exit 1; }
# shellcheck disable=SC2086
sha256sum $files > SHA256SUMS
cat SHA256SUMS
