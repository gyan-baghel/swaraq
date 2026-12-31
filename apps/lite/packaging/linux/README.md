# Linux packaging

Everything that turns the `vanuku-dictate` binary into something a person can install. Nothing in here
changes how the program is built; `cargo build --release` still works on its own.

| Artifact                                 | What it is                                                  | Built by                            |
| ---------------------------------------- | ----------------------------------------------------------- | ----------------------------------- |
| `vanuku-dictate-<v>-linux-<arch>.tar.gz` | binary + `install.sh` / `uninstall.sh`, per-user by default | `build.sh tarball`                  |
| `vanuku-dictate_<v>-1_<arch>.deb`        | Debian, Ubuntu and relatives                                | `build.sh deb` (cargo-deb)          |
| `vanuku-dictate-<v>-1.<arch>.rpm`        | Fedora, openSUSE and relatives                              | `build.sh rpm` (cargo-generate-rpm) |
| `Vanuku_Dictate-<v>-<arch>.AppImage`     | one file, no install                                        | `build.sh appimage`                 |
| `vanuku-dictate-<v>.flatpak`             | sandboxed install                                           | `flatpak/build.sh`                  |

Only x86_64 is scripted. The release workflow is `.github/workflows/release.yml` (see "Status").

## Build everything

The binary needs at least the glibc of the machine that builds it, so build on an old one. The
`Containerfile` is Ubuntu 22.04 (glibc 2.35); the resulting binary needs glibc 2.34 or newer.

```sh
cd apps/lite
podman build -t vanuku-dictate-pkg -f packaging/linux/Containerfile packaging/linux
podman run -d --name vanuku-pkg-build vanuku-dictate-pkg sleep infinity
podman cp . vanuku-pkg-build:/build
podman exec -w /build vanuku-pkg-build packaging/linux/build.sh all
podman cp vanuku-pkg-build:/build/dist ./dist
podman rm -f vanuku-pkg-build
```

Or directly on a machine that has `cargo`, ALSA headers (`libasound2-dev` / `alsa-lib-devel`),
`cargo-deb`, `cargo-generate-rpm`, `cargo-bundle-licenses` and `python3`: `packaging/linux/build.sh all`.
Artifacts land in `apps/lite/dist/`. `build.sh binary|licences|tarball|deb|rpm|appimage` builds one;
`sha256sums.sh [folder]` writes `SHA256SUMS`.

## Notices

Every artifact carries `NOTICE.txt` (Apache-2.0 credit for the vendored `tinyasr`, the model, Silero
and the YODAS CC BY 3.0 credit), `LICENSE.tinyasr` (copied from `vendor/tinyasr/LICENSE`) and
`THIRD-PARTY-LICENSES.txt`, generated from the dependency tree by `cargo-bundle-licenses` at build
time (about 390 KB, not committed). The language packs are not packaged: they are downloaded on first
run.

## How each one behaves

- **Tarball:** `./install.sh` copies into `~/.local` (no root). `--system` uses `/usr/local`,
  `--prefix DIR` anything else. The menu entry is rewritten to name the binary by full path.
  `./uninstall.sh` stops the daemon, removes the start-at-login entry and the files, and leaves your
  settings and model alone.
- **.deb / .rpm:** install to `/usr`. The desktop entry in `/usr/share/applications` is found by the
  program, so `setup` does not write a second one into your home.
- **AppImage:** contains the binary only. It deliberately does **not** bundle `libasound`: ALSA finds
  its sound-server plugins relative to its own install, so a bundled copy can miss PipeWire or
  PulseAudio. It needs the host's `libasound.so.2`. The desktop entry and start-at-login entry
  written by `setup` point at the `.AppImage` file (`$APPIMAGE`), not the temporary mount. Double
  clicking it (no terminal) starts the daemon.
- **Flatpak:** `vanuku-dictate` detects the sandbox (`/.flatpak-info`) and skips the host-only portal
  `Register` call; start at login goes through the Background portal.

## Status: what has been checked

As of the first
packaging pass:

- Built in Ubuntu 22.04 and **installed and removed** for real: `.deb` in Debian 12, `.rpm` in
  Fedora 44, tarball `install.sh` / `uninstall.sh` in Debian 12. `--version` and `doctor` ran in each.
- The AppImage was built and run with `--appimage-extract-and-run` in Debian 12 (the container has no
  FUSE), so the FUSE mount path itself is untested.
- None of them was run on a real desktop session: shortcuts, typing and the tray are verified only
  for the plain binary on GNOME Wayland, not through a package.
- The Flatpak was built with `flatpak-builder` (Freedesktop 25.08 SDK, offline crates) in a privileged
  Fedora 44 container, installed there, and `--version` and `doctor` ran inside its sandbox (the
  microphone resolved through PulseAudio). It has not been run on a desktop, so the portals, the
  tray names and start-at-login through the Background portal are unconfirmed.
- `release.yml` has **never run on GitHub**.

## Flatpak notes

`flatpak/com.vanuku.Dictate.yml` builds from this folder with the crate list in
`flatpak/cargo-sources.json`. That file is generated from `Cargo.lock`; run
`flatpak/generate-sources.sh` again whenever the lock changes (it pins `flatpak-cargo-generator` by
commit). The sandbox permissions are written from the documentation and have not been confirmed on a
desktop: audio via the PulseAudio socket, network for the one-time model download, the notification
service, and the StatusNotifier names for the tray. A Flatpak that is ever to go on Flathub also needs
a reviewed metainfo (screenshots, a real release history, a licence file in the repository).

## Placeholders to replace

- `maintainer` in `Cargo.toml` (`[package.metadata.deb]`) is a placeholder address.
- `metainfo.xml` has no `<url>` entries and no screenshots; add them when the repository and site
  addresses are decided.
