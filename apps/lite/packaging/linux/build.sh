#!/usr/bin/env bash
# Build the Linux release artifacts into apps/lite/dist.
#
#   packaging/linux/build.sh [binary|licences|tarball|deb|rpm|appimage|all]
#
# Run it where the binary should be built: its glibc floor is that machine's glibc. The release
# environment is the Ubuntu 22.04 image in ./Containerfile (glibc 2.35); see README.md in this folder.
# Needs: cargo, libasound2-dev (or alsa-lib-devel), and per artifact: cargo-bundle-licenses,
# cargo-deb, cargo-generate-rpm, curl (for appimagetool).
set -euo pipefail

cd "$(dirname "$0")/../.."          # apps/lite
what=${1:-all}
arch=$(uname -m)
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
dist=dist
bin=target/release/swaraq-lite
pkg=packaging/linux
mkdir -p "$dist"

# Fixed timestamp so two builds of the same commit give the same archive bytes.
epoch=${SOURCE_DATE_EPOCH:-$(git log -1 --format=%ct 2>/dev/null || date +%s)}

# appimagetool is pinned by version and checked against this SHA-256 (x86_64 only).
APPIMAGETOOL_URL=https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage
APPIMAGETOOL_SHA256=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0

binary() {
    cargo build --release --locked
    # The oldest glibc this binary can run on, so the number is a fact and not a guess.
    floor=$(objdump -T "$bin" | grep -o 'GLIBC_[0-9.]*' | sort -u -V | tail -n 1)
    echo "binary: $bin ($(du -h "$bin" | cut -f1)), needs glibc >= ${floor#GLIBC_}"
    echo "links: $(objdump -p "$bin" | awk '/NEEDED/ {printf "%s ", $2}')"
}

licences() {
    # Every licence text of every crate in the build, for the notice the packages carry.
    cargo bundle-licenses --format json --output "$dist/THIRD-PARTY-LICENSES.json" >/dev/null 2>&1
    python3 "$pkg/licences-to-text.py" "$dist/THIRD-PARTY-LICENSES.json" > "$dist/THIRD-PARTY-LICENSES.txt"
    rm -f "$dist/THIRD-PARTY-LICENSES.json"
    echo "licences: $dist/THIRD-PARTY-LICENSES.txt ($(du -h "$dist/THIRD-PARTY-LICENSES.txt" | cut -f1))"
}

tarball() {
    local name=swaraq-lite-$version-linux-$arch
    local stage=$dist/$name
    rm -rf "$stage"
    install -Dm755 "$bin" "$stage/bin/swaraq-lite"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.desktop" "$stage/share/applications/com.vanuku.swaraq.Lite.desktop"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.svg" "$stage/share/icons/hicolor/scalable/apps/com.vanuku.swaraq.Lite.svg"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.metainfo.xml" "$stage/share/metainfo/com.vanuku.swaraq.Lite.metainfo.xml"
    install -Dm644 "$pkg/NOTICE.txt" "$stage/share/doc/swaraq-lite/NOTICE.txt"
    install -Dm644 vendor/tinyasr/LICENSE "$stage/share/doc/swaraq-lite/LICENSE.tinyasr"
    install -Dm644 "$dist/THIRD-PARTY-LICENSES.txt" "$stage/share/doc/swaraq-lite/THIRD-PARTY-LICENSES.txt"
    install -Dm755 "$pkg/tarball/install.sh" "$stage/install.sh"
    install -Dm755 "$pkg/tarball/uninstall.sh" "$stage/uninstall.sh"
    install -Dm644 "$pkg/tarball/README.txt" "$stage/README.txt"
    tar -C "$dist" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$epoch" \
        -cf - "$name" | gzip -9n > "$dist/$name.tar.gz"
    rm -rf "$stage"
    echo "tarball: $dist/$name.tar.gz ($(du -h "$dist/$name.tar.gz" | cut -f1))"
}

deb() {
    cargo deb --no-build --no-strip --output "$dist/"
}

rpm() {
    cargo generate-rpm --output "$dist/"
}

appimage() {
    local appdir=$dist/Swaraq_Lite.AppDir
    local tool=$dist/.appimagetool
    local out=$dist/Swaraq_Lite-$version-$arch.AppImage
    [ "$arch" = x86_64 ] || { echo "appimage: only x86_64 is scripted" >&2; return 1; }
    rm -rf "$appdir"
    install -Dm755 "$bin" "$appdir/usr/bin/swaraq-lite"
    install -Dm755 "$pkg/appimage/AppRun" "$appdir/AppRun"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.desktop" "$appdir/com.vanuku.swaraq.Lite.desktop"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.svg" "$appdir/com.vanuku.swaraq.Lite.svg"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.svg" "$appdir/usr/share/icons/hicolor/scalable/apps/com.vanuku.swaraq.Lite.svg"
    install -Dm644 "$pkg/com.vanuku.swaraq.Lite.metainfo.xml" "$appdir/usr/share/metainfo/com.vanuku.swaraq.Lite.metainfo.xml"
    install -Dm644 "$pkg/NOTICE.txt" "$appdir/usr/share/doc/swaraq-lite/NOTICE.txt"
    install -Dm644 vendor/tinyasr/LICENSE "$appdir/usr/share/doc/swaraq-lite/LICENSE.tinyasr"
    install -Dm644 "$dist/THIRD-PARTY-LICENSES.txt" "$appdir/usr/share/doc/swaraq-lite/THIRD-PARTY-LICENSES.txt"
    ln -sf com.vanuku.swaraq.Lite.svg "$appdir/.DirIcon"

    if [ ! -x "$tool" ]; then
        curl -fsSL "$APPIMAGETOOL_URL" -o "$tool"
        echo "$APPIMAGETOOL_SHA256  $tool" | sha256sum -c - >/dev/null
        chmod +x "$tool"
    fi
    # --appimage-extract-and-run: build machines and containers often have no FUSE.
    ARCH=$arch "$tool" --appimage-extract-and-run --no-appstream "$appdir" "$out"
    rm -rf "$appdir"
    echo "appimage: $out ($(du -h "$out" | cut -f1))"
}

case "$what" in
    binary) binary ;;
    licences) licences ;;
    tarball) binary; licences; tarball ;;
    deb) binary; licences; deb ;;
    rpm) binary; licences; rpm ;;
    appimage) binary; licences; appimage ;;
    all) binary; licences; tarball; deb; rpm; appimage; "$pkg/sha256sums.sh" "$dist" ;;
    *) echo "usage: $0 [binary|licences|tarball|deb|rpm|appimage|all]" >&2; exit 2 ;;
esac
