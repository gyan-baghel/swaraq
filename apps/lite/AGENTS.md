# AGENTS.md: Vanuku Dictate

Guidance for anyone (person or tool) changing `apps/lite`. Repository-wide rules (git) are in the
[root AGENTS.md](../../AGENTS.md). Read [README.md](README.md) for what the app is,
[docs/Architecture.md](docs/Architecture.md) for the design and decisions, and
[docs/Improvements.md](docs/Improvements.md) for ideas that are **not** adopted.

## What this is

A small, offline dictation tool for Hindi, Marathi and Urdu on Telegram's TinyASR. One Rust crate
(library plus binary), its own Cargo workspace, no dependency outside this folder. Threads and
channels, no async runtime in our code.

- **Linux (GNOME on Wayland): tested by the owner.** Everything goes through the desktop portals.
- **Windows: compiles and links, has never been run.** Say so every time you mention it.
- **macOS: written, has never been run.** It is compile-checked for the Apple targets only with
  stand-ins for `cpal` and `ureq` (they need the macOS SDK), so `audio/capture.rs`, `asr/fetch/http.rs`
  and the link step are unchecked. Say so every time you mention it.
- **Packaging** (`packaging/`): built in containers, never tried on a desktop; `release.yml` has never
  run on GitHub.

## Layout

```
src/daemon.rs        the dictation loop, written once for every platform
src/platform.rs      the seam: Hotkey, Event, Status, and the Inserter and Ui traits
src/linux/           portals (shortcuts, typist, tray, notify), desktop entry; app.rs has the Linux commands
src/windows/         keyboard hook, SendInput, tray, autostart (never run)
src/macos/           event tap, Unicode typing, menu-bar item, LaunchAgent (never run); macos_pure is tested everywhere
packaging/           linux (tarball, deb, rpm, AppImage, Flatpak) and macos (.app script)
src/triggers.rs      shortcut syntax and key-chord logic, pure, tested on every platform
src/hold.rs          press/release state machine and the lost-release watchdog
src/asr/             the only code that touches TinyASR (engine, catalog, install, fetch)
src/audio/           cpal capture and rubato resampling
vendor/tinyasr/      upstream source, unmodified (see VENDORED.md)
docs/                design and backlog
```

New behaviour that does not depend on the operating system belongs in `daemon.rs` or a pure module,
with unit tests. A platform module only translates between the OS and `platform::Event`.

## Building and checking

The host has `cargo` but not the ALSA headers, so build in a throwaway container (never reuse the
owner's own toolbox containers):

```sh
podman run -d --name vanuku-dictate-build --user root --userns=keep-id --security-opt label=disable \
  -v "$PWD":/work -v <scratch>:/scratch registry.fedoraproject.org/fedora-toolbox:44 sleep infinity
# inside: dnf install gcc gcc-c++ make perl-FindBin perl-IPC-Cmd alsa-lib-devel; install rustup with
# RUSTUP_HOME and CARGO_HOME in /scratch, and use CARGO_TARGET_DIR=/scratch/target
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --lib
cargo build --release
```

For Windows add `mingw64-gcc`, `rustup target add x86_64-pc-windows-gnu`, a **separate**
`CARGO_TARGET_DIR`, and run `cargo clippy --target x86_64-pc-windows-gnu --all-targets`. Fix file
ownership of `Cargo.lock` afterwards (`chown 1000:1000`), and remove the container and scratch
directories when done. Docs are formatted with Prettier (`npx prettier --check "apps/lite/*.md" "apps/lite/docs/*.md"` from the repo root).

## Rules that are easy to break

- **Do not implement the two "size options"** (system `curl` for downloads, embedding the model) in
  Architecture.md. If you find either implemented, ask the owner about rolling it back. The Cargo
  features `fetch-curl` and `embed-model` must stay undeclared.
- **Never log what was dictated above debug level.** The info log shows a character count only.
- **Never write audio or transcripts to disk** unless the user explicitly asks (`record --save`).
- **The vendored `tinyasr` is unmodified.** Never depend on the crates.io `tinyasr` (0.1.0 is GPL) or on
  a git dependency (it clones about 2 GB). To update, copy a commit at or after `ded454f`.
- **Pinned model files.** Every pack in `asr/catalog.rs` needs the upstream revision, file sizes and
  SHA-256 from that revision. Never fill a hash from memory.
- **Shortcut ids are remembered by the desktop** (`hold-to-talk`, `hold-to-talk-terminal`, `cancel`,
  `next-language`). Never rename one.
- **`zbus` stays on 5** with `blocking-api` and `async-io` (6 removed the blocking module; `ksni` would
  pull in a second async runtime). The minimum Rust is 1.89 (file locking, let-chains).
- **Portals, not devices.** Do not add `evdev` or `uinput` access without the owner's decision; the
  reasons and the measurements are in Architecture.md.
- **Typing non-Latin text as key presses does not work on GNOME**: the compositor drops the keys.
  Clipboard plus paste does. Do not "simplify" this.
- **Packs:** one language per decode; switching language inside a pack costs nothing, switching packs
  reloads the model.

## Writing and verification

- **Claim only what was run.** Mark anything unverified as unverified, in code comments, docs and
  messages. Distinguish "unit-tested", "ran on the owner's GNOME machine", "compiles for Windows" and
  "never run".
- When a live test finds that a design assumption was wrong, record that in Architecture.md (see the
  clipboard-restore story there), not only the fix.
- Tests that touch the real desktop (shortcuts, paste, tray) need the owner at the screen: ask them
  before running anything that injects keys or opens a permission dialog, and never inject outside a
  window you control.
- Keep `README.md` (how to use it), `docs/Architecture.md` (why it is built this way) and
  `docs/Improvements.md` (what is not adopted) in step with the code. Record decisions in the decision
  log in the same change.
