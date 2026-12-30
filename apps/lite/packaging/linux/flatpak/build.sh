#!/bin/sh
# Build the Flatpak inside a throwaway privileged podman container, so nothing is installed on the
# host. Needs podman and network access (it downloads the ~1.5 GB Freedesktop SDK once, inside the
# container, and discards it afterwards).
#
#   packaging/linux/flatpak/build.sh        -> dist/swaraq-lite-<version>.flatpak
#
# On a machine that already has flatpak-builder, run this instead:
#   flatpak-builder --user --install-deps-from=flathub --force-clean --install build-dir \
#       com.vanuku.swaraq.Lite.yml
set -eu
cd "$(dirname "$0")/../../.."          # apps/lite
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
name=swaraq-lite-flatpak-build
image=${FLATPAK_BUILD_IMAGE:-registry.fedoraproject.org/fedora:latest}
mkdir -p dist

podman rm -f "$name" >/dev/null 2>&1 || true
podman run -d --name "$name" --privileged --security-opt label=disable "$image" sleep infinity >/dev/null
trap 'podman rm -f "$name" >/dev/null 2>&1 || true' EXIT

podman exec "$name" dnf install -y -q flatpak flatpak-builder python3-aiohttp python3-tomlkit curl
podman exec "$name" mkdir -p /src
podman cp . "$name:/src/lite"
podman exec "$name" sh -ec '
    cd /src/lite
    rm -rf dist target
    # Always rebuild the crate list from the Cargo.lock being built.
    packaging/linux/flatpak/generate-sources.sh
    flatpak remote-add --user --if-not-exists flathub https://dl.flathub.org/repo/flathub.flatpakrepo
    cd packaging/linux/flatpak
    flatpak-builder --user --disable-rofiles-fuse --install-deps-from=flathub --force-clean \
        --repo=/src/repo /src/build com.vanuku.swaraq.Lite.yml
    flatpak build-bundle /src/repo /src/out.flatpak com.vanuku.swaraq.Lite
'
podman cp "$name:/src/out.flatpak" "dist/swaraq-lite-$version.flatpak"
echo "built dist/swaraq-lite-$version.flatpak"
