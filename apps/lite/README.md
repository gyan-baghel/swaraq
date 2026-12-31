# Vanuku Dictate

_A very small, native, private dictation tool. Hold a key, speak, release — the words appear where your cursor is._

> **Status: usable on Linux (GNOME on Wayland). Windows and macOS versions are written and compile,
> but have never been run.** On GNOME you hold a key, speak Hindi, release, and the text is pasted where
> your cursor is. That was tested by the project owner on one machine, including the terminal
> shortcut, clipboard restore, the cancel key and the language key. The tray icon was tested only
> against a stand-in tray host, because plain GNOME shows no tray. See [Try it](#try-it),
> [Known limits](#known-limits), [Windows](#windows-compiles-never-run) and
> [macOS](#macos-compiles-never-run).
> [Architecture.md](docs/Architecture.md) describes the whole design and the milestones.

## What this is

Vanuku Dictate is the app in this repository. It was built beside a larger Tauri desktop app
(`apps/desktop`, with Nemotron, Parakeet and SraVaani models, English, and a settings window), which
has since been removed from the tree; it stays in the git history. It does the same core job, on-device dictation
into any window, with one deliberate constraint:

**It uses [TinyASR](https://github.com/dkaraush/tinyasr) as its only speech engine, and is a single
native Rust binary.** There is no webview and no ONNX Runtime; it needs Rust to build and about 120 MiB
of memory to run, and a language pack is 30 to 38 MiB instead of 132 MB to 2.6 GB.

**It is a self-contained Cargo project.** It is its own Cargo workspace with its own `Cargo.lock` and
its own vendored copy of TinyASR (`vendor/tinyasr`), and nothing outside `apps/lite` is a
dependency (the website in `apps/web` is separate). It builds with `cargo build` from this folder alone. See
[Architecture.md](docs/Architecture.md#reuse-from-the-desktop-app).

## Why TinyASR

TinyASR is Telegram's on-device speech recognizer: int4 Zipformer models, a Rust library with SIMD
kernels, and **no runtime dependencies**. It reads its own model format and runs Silero VAD itself,
so none of the ONNX Runtime stack comes along.

What the upstream project documents, and what we are relying on:

- About **30–38 MiB per model** and **about 120 MiB of RAM**, for 75 languages in language packs.
- **Streaming and full-context modes.** A live `Session` produces text while you speak; a
  `Transcription` re-decodes a finished recording with more context.
- Punctuation, capitalisation, word timestamps and end-of-turn detection built in.
- Speed figures from upstream's own benchmarks: roughly 48× realtime on a Samsung Galaxy Z Fold7 and
  roughly 155× realtime on Apple M5 Pro (4 threads). **We have not measured it on our own targets**;
  that is the first benchmark we will take (see the roadmap).
- **Licence: Apache-2.0**, code and weights, since upstream's commit `ded454f` (2026-12-29). Earlier
  commits and the crates.io `0.1.0` release are **GPL**; we must never depend on those. See
  [Licensing](#licensing).

## What we are trying to achieve

1. **Hold-to-talk dictation that works in every application.** Press and hold a key, speak, release.
   The text is inserted into whichever window has focus.
2. **Private by construction.** Audio is processed in memory and never written to disk or sent
   anywhere. After the one-time model download the app needs no network.
3. **Small.** A single binary with no webview, no JavaScript and no ML runtime. Targets (to be
   verified, not yet measured):
   - binary under 10 MB, stripped, not counting the model;
   - nothing but a tray icon running while idle, with the model unloaded after a configurable period;
   - roughly 120 MiB resident while the model is loaded (upstream's figure);
   - no CPU use while idle.
4. **Good for Indian languages first.** TinyASR's Hindi, Marathi and Urdu pack is 30.4 MiB and, per
   upstream's FLEURS benchmark, scores well against the platform recognizers it was compared with.
   Tamil, Telugu, Kannada, Malayalam, Bengali, Gujarati, Punjabi, Odia and Assamese ship in other
   packs, and English is in the `en-*` packs. Everything TinyASR supports is reachable by choosing a
   pack.
5. **Honest about hard problems.** Typing non-Latin text into other applications is the hardest part
   of this project, and so is global hold-to-talk on Wayland, Windows and macOS. Those are design
   problems we name up front in [Architecture.md](docs/Architecture.md), not details to discover late.

### Non-goals

- A settings GUI, history browser or onboarding wizard. Configuration is a TOML file plus a tray menu.
- Any other speech engine. A model that is not TinyASR would need a different app; the former
  desktop app, which had several engines, is in the git history.
- Cloud transcription, accounts, telemetry or auto-update.
- LLM post-processing, command mode, or "replace the selected text" editing.
- Mobile and browser builds, even though TinyASR itself can target WebAssembly.

## How it works, briefly

```
 hold key ─► microphone ─► resample to 16 kHz mono ─► TinyASR ─► text ─► focused window
 (evdev, hook,    (cpal)        (rubato)             (Session or      (type or paste)
  event tap)                                          Transcription)
```

1. A global key listener reports key **down** and key **up**.
2. On key down the microphone opens at once and audio is converted to 16 kHz mono. Audio is held
   while the model loads, so the start of a sentence is not lost.
3. TinyASR turns it into words. Words marked _Commit_ are final and never change; _Partial_ words
   are provisional and may be shown in an overlay.
4. On key up the recording is finalised and the text is inserted into the focused application. A
   press shorter than about 300 ms is treated as an accident and discarded.

Two decoding modes are planned. **On-release** decodes with TinyASR's more accurate full-context
pass, working through finished sentences while you are still speaking, and inserts everything in one
go when you let go. **Live** streams committed text into the window
as you speak. Details and trade-offs are in [Architecture.md](docs/Architecture.md#decoding-modes).

## Tech stack

| Concern                           | Choice                                                                                                                 | Why                                                                                      |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- |
| Language                          | Rust, edition 2024 (stable ≥ 1.85)                                                                                     | TinyASR is edition 2024; one toolchain, one binary                                       |
| Speech recognition                | `tinyasr`, vendored                                                                                                    | Zero dependencies, Apache-2.0 at the pinned commit                                       |
| Audio capture                     | `cpal`                                                                                                                 | The same crate the desktop app already uses and has tested                               |
| Resampling                        | `rubato`                                                                                                               | Same; pure Rust                                                                          |
| Hotkey, Linux                     | The GlobalShortcuts portal                                                                                             | Reports key press and release on Wayland and X11 alike, and needs no input-device access |
| Hotkey, Windows and macOS         | A low-level keyboard hook (`windows-sys`); a `CGEventTap` (`core-graphics`)                                            | Neither can report key release through a normal shortcut API                             |
| Text insertion, Linux             | The RemoteDesktop and Clipboard portals (set the clipboard, send Ctrl+V); `/dev/uinput` as the fallback                | Spiked on GNOME: works for Hindi, Marathi and Urdu, and the permission is remembered     |
| Text insertion, Windows and macOS | `SendInput` and `CGEventKeyboardSetUnicodeString`, no clipboard                                                        | Types Unicode directly                                                                   |
| Clipboard                         | The Clipboard portal on Linux                                                                                          | Set, paste, then restore the previous text                                               |
| Tray                              | A hand-written StatusNotifierItem on `zbus` (Linux); `Shell_NotifyIconW` (Windows); `NSStatusItem` via `objc2` (macOS) | Avoids pulling GTK or a second async runtime in                                          |
| Model download                    | A small blocking HTTP client with rustls, plus `sha2` and `flate2`                                                     | Pinned revision, checksum, gunzip; no async runtime                                      |
| Config                            | `serde` + `toml`                                                                                                       | A human-editable file                                                                    |
| Concurrency                       | Plain threads and channels                                                                                             | No async runtime is needed                                                               |

The reasoning behind each row, including the alternatives rejected, is in
[Architecture.md](docs/Architecture.md#technology-choices). Candidates are marked as candidates there;
versions are pinned in `Cargo.lock`. Rows that read like a plan (for example `evdev`) were the original
design; what is built is described in Architecture.md.

## Languages

TinyASR ships **language packs**, not single-language models, and a session recognizes **exactly
one** language chosen from the pack. A pack is one file, so you download only what you need.

All **38 upstream packs** are in the catalog, each pinned to the upstream revision with a size and
SHA-256 taken from it. The first five are the ones most people want:

| Pack          | Languages                              | Download |
| ------------- | -------------------------------------- | -------- |
| `hi-mr-ur`    | Hindi, Marathi, Urdu (**the default**) | 32.2 MiB |
| `en-es-it-pt` | English, Spanish, Italian, Portuguese  | 32.6 MiB |
| `en-ru-uk`    | English, Russian, Ukrainian            | 33.7 MiB |
| `en-fa`       | English, Persian                       | 30.6 MiB |
| `en-km`       | English, Khmer                         | 30.6 MiB |

`vanuku-dictate models` lists every pack with its size, languages and whether it is installed. To use
one, run `vanuku-dictate setup --pack en-es-it-pt`, or `vanuku-dictate run --pack en-es-it-pt` for one run,
or set `pack = "en-es-it-pt"` in the config file (the command line wins over the file). Only one
pack is loaded at a time; a pack holds several languages, and the language key and tray switch
between them without reloading.

What was checked: every pack was downloaded, passed its checksum and size check, and loaded, and
every language code was accepted. Recognition was tried only for the four English packs and for Spanish,
Italian and Persian, using synthesized speech, where some words came out wrong. **Quality in the other
packs, and in Marathi and Urdu, has not been judged**; upstream's README has its own figures.

**Choosing the language.** There is no auto-detect in a live session, because the language is needed
before the first word. The default is a language in the config file. TinyASR has a separate 4 MiB
language-ID model that could pick one from the first second of speech; whether to use it is an open
question in the architecture.

## Platform support

|                | Linux (GNOME Wayland: **tested**)                           | Windows (**never run**) | macOS (**never run**)                         |
| -------------- | ----------------------------------------------------------- | ----------------------- | --------------------------------------------- |
| Hold-to-talk   | GlobalShortcuts portal                                      | low-level keyboard hook | `CGEventTap` (Input Monitoring/Accessibility) |
| Inserting text | Clipboard portal, then Ctrl+V; previous text restored       | Unicode `SendInput`     | Unicode `CGEvent` keystrokes                  |
| Tray           | StatusNotifierItem (GNOME needs the AppIndicator extension) | Shell notify icon       | `NSStatusItem` menu-bar item                  |
| Start at login | autostart `.desktop` entry                                  | `Run` registry value    | LaunchAgent                                   |

Linux uses the **portals**, not `evdev` (the original plan). Windows and macOS are written and
compile (macOS only with the microphone and download layers stubbed, since the macOS SDK is not
available here), but nobody has run either. Treat them as untested code, not as supported platforms.

## Licensing

- **Vanuku Dictate** is MIT, like the rest of the repository.
- **TinyASR code and models** are Apache-2.0 from upstream commit `ded454f` (2026-12-29) onward; we
  vendor `c2e03f2`, which is after it. Apache-2.0 requires keeping the licence text with the source;
  the vendored copy does that.
- **Do not use the crates.io `tinyasr` 0.1.0 release.** It is GPL-3.0-or-later. Upstream relicensed
  to Apache-2.0 afterwards and, at the time of writing, has not published a new release.
- **Do not add `tinyasr` as a git dependency.** Upstream's repository holds every language pack and
  is about 2 GB; cargo would clone all of it. Vendor the source instead.
- **Silero VAD**, which ships with the models, is MIT.
- TinyASR's training data includes YODAS v3, which is CC BY 3.0. Upstream points to the dataset card
  for attribution, and we carry that attribution in the License section of the root `README.md`.

This is an engineering summary, not legal advice.

## Roadmap

| Milestone           | Outcome                                                                                                                                                                                      |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M0 Foundations**  | Cargo project, model download with checksum, `transcribe file.wav` prints text, `bench` reports speed and memory                                                                             |
| **M1 Microphone**   | Record from the mic and transcribe on release, from the command line                                                                                                                         |
| **M2 Linux daemon** | **Built and used on GNOME Wayland:** hold-to-talk, paste, clipboard restore, terminal shortcut, cancel key, language key, tray icon, config, `setup`, `doctor`. Not yet: KDE and X11 testing |
| **M3 Live mode**    | Streaming commits and an optional partial-text overlay                                                                                                                                       |
| **M4 Windows**      | **Written, compiles, never run:** keyboard hook, Unicode typing, tray, autostart                                                                                                             |
| **M5 macOS**        | **Written, compiles with stand-ins, never run:** event tap, Unicode typing, menu-bar item, LaunchAgent, `.app` bundle script                                                                 |
| **M6 Release**      | **Built locally, never run on GitHub:** tarball, `.deb`, `.rpm`, AppImage, Flatpak and a tag-triggered release workflow. Not yet: a binary-size gate                                         |

Acceptance criteria for each are in [Architecture.md](docs/Architecture.md#milestones-and-acceptance).

Ideas beyond this roadmap, none of them approved, are collected in
[Improvements.md](docs/Improvements.md).

## Repository layout

```
apps/lite/
├── README.md          this file
├── AGENTS.md          guidance for people and tools working in this folder
├── docs/
│   ├── Architecture.md  design, decisions, risks, milestones
│   └── Improvements.md  backlog of ideas, none adopted
├── Cargo.toml         its own workspace root; no dependency outside this folder
├── Cargo.lock
├── rust-toolchain.toml
├── vendor/tinyasr/    Telegram's TinyASR, unmodified, with VENDORED.md
└── src/               what exists today is listed in docs/Architecture.md
```

## Try it

Needs Rust 1.89 or newer, plus the ALSA development files (`alsa-lib-devel` on Fedora,
`libasound2-dev` on Debian and Ubuntu). From this folder:

```sh
cargo build --release
./target/release/vanuku-dictate setup      # one-time: model, desktop entry, permissions
./target/release/vanuku-dictate run        # start the dictation daemon
```

`setup` asks before each step and shows what it does: it writes a config file, downloads the Hindi,
Marathi and Urdu pack (about 32 MiB, checksum-verified), installs a `.desktop` entry that GNOME needs
to identify the app, and asks the desktop for two permissions (global shortcuts and keyboard
control). GNOME shows a dialog for each; approve both and the app remembers them. Add `--yes` to skip
the questions, and `--autostart` to start at login.

The shortcuts (all are suggestions: GNOME keeps whichever trigger you approved). To change them, choose
**Change shortcuts…** in the tray menu, which asks the desktop to open its own shortcut editor
(untried on GNOME until the owner tests it; if it does not open, use Settings, Keyboard, Shortcuts):

| Keys                          | What it does                                                        |
| ----------------------------- | ------------------------------------------------------------------- |
| Hold **Ctrl+Alt+Space**       | Speak; on release the text is pasted with Ctrl+V                    |
| Hold **Ctrl+Alt+Shift+Space** | Same, but pastes with Ctrl+Shift+V, for terminals                   |
| **Ctrl+Alt+Esc**              | Cancel: drop the recording, or the dictation still being recognised |
| **Ctrl+Alt+L**                | Next language (Hindi, Marathi, Urdu); the choice is remembered      |

The text goes through the clipboard, then your previous clipboard text is put back.

A **status icon** is published where the desktop has a tray. Its menu has the status (with an icon), a
**Language** drop-down, a **Mode** drop-down (Standard recognises after you let go; Live recognises while
you speak and is experimental; the choice is remembered like the language), **Change shortcuts…** and Quit.
The look (colours, corners, spacing) is GNOME's own; we only choose the rows, the labels and the icons. published where the desktop has a tray. Plain
GNOME has none: it needs the AppIndicator extension, and `doctor` tells you whether a tray host is
running. Without one, everything else works the same.

Other commands:

```sh
vanuku-dictate doctor                          # checks the session, permissions, microphone, key repeat
vanuku-dictate insert-test                     # pastes a sample Hindi sentence after a countdown
vanuku-dictate run --language mr               # Marathi for this run only (hi, mr, ur)
vanuku-dictate run --pack en-es-it-pt          # another language pack for this run only
vanuku-dictate models                          # every pack: size, languages, installed or not
vanuku-dictate models list | install | remove
vanuku-dictate transcribe clip.wav [--language mr]
vanuku-dictate transcribe clip.wav --live --realtime   # what live mode recognises, sentence by sentence
vanuku-dictate bench clip.wav                  # load time, real-time factor, peak memory
vanuku-dictate devices                         # list microphones
vanuku-dictate record --save last.wav          # speak, press Enter, read the text
```

### Running it without a terminal

You do not need a terminal after `setup`:

- **Start it from the app menu:** `setup` installs a "Vanuku Dictate" entry, so press Super and type
  "Vanuku Dictate". Launching it again while it runs does nothing (it says it is already running).
- **Start it from a terminal and keep the terminal free:** `vanuku-dictate start` runs the daemon in the
  background and returns at once. Closing the window or pressing Ctrl+C afterwards does not stop it.
  (`vanuku-dictate run` is the foreground version: it keeps the terminal and prints the log, which is
  useful when something is wrong.)
- **Start it at login:** `vanuku-dictate autostart on` (and `off` to undo). `setup --autostart` does the
  same.
- **Stop it:** choose Quit from the tray menu, or run `vanuku-dictate stop`.
- **Logs:** with no terminal they go to `~/.local/state/vanuku-dictate/vanuku-dictate.log` (restarted when
  it passes 1 MiB). In a terminal they print there; set `VANUKU_DICTATE_LOG=debug` to see the recognised text
  (it is never logged at the default level). `doctor` shows whether it is running and where the log is.

### Settings

`~/.config/vanuku-dictate/config.toml` (override with `VANUKU_DICTATE_CONFIG`) is written by `setup` with
every option commented:

| Option              | Default                | Meaning                                                                          |
| ------------------- | ---------------------- | -------------------------------------------------------------------------------- |
| `pack`              | `hi-mr-ur`             | Which model pack to use (`vanuku-dictate models` lists them); `--pack` overrides |
| `language`          | the pack's first       | A language code from the pack, such as `hi`, `mr`, `ur` or `en`                  |
| `trigger`           | `CTRL+ALT+space`       | Suggested shortcut; the desktop may keep another one you approved                |
| `paste`             | `ctrl+v`               | Use `ctrl+shift+v` for terminals                                                 |
| `min_hold_ms`       | `300`                  | Holds shorter than this are treated as accidental taps and discarded             |
| `max_seconds`       | `120`                  | Longest single dictation                                                         |
| `terminal_trigger`  | `CTRL+ALT+SHIFT+space` | Second shortcut that pastes with Ctrl+Shift+V, for terminals; `""` turns it off  |
| `restore_clipboard` | `true`                 | Put the previous clipboard text back after pasting                               |
| `cancel_trigger`    | `CTRL+ALT+Escape`      | Cancels the dictation in progress; `""` turns it off                             |
| `language_trigger`  | `CTRL+ALT+L`           | Switches to the next language; `""` turns it off                                 |
| `tray`              | `true`                 | Publish the status icon, where the desktop has a tray                            |
| `paste_delay_ms`    | `100`                  | Wait between setting the clipboard and pressing Ctrl+V                           |
| `notifications`     | `true`                 | Desktop notifications for errors and a missing model                             |
| `decoding`          | `on-release`           | `live` (experimental) recognises while you speak; the tray menu overrides it     |
| `partial_text`      | `true`                 | With `live`, words not final yet in the tray tooltip (GNOME draws none)          |

### Known limits

- **Clipboard restore keeps text only.** An image or other non-text content on the clipboard is
  replaced by the dictated text, and text a password manager marks as secret is never kept. The
  daemon holds the last text you copied in memory so it can put it back; it is never written to disk.
- **GNOME asks once more** for the terminal shortcut the first time it is bound.
- **Only GNOME on Wayland has been tried.** KDE, X11, Qt, browsers and Electron are untested.
- If you release the modifiers before the main key, GNOME never reports the release; the app
  notices by the missing key repeat (needs key repeat enabled, which is the default).
- **The tray icon is verified only against a stand-in host** (a script that plays the AppIndicator
  extension): the icon properties, the menu, picking a language and Quit all worked, but nobody has
  seen it drawn on a real desktop.
- Cancel stops the result from being pasted; it does not interrupt a recognition already running
  (a typical one takes under half a second).
- **Live mode (`decoding = "live"`) is experimental.** It recognises while you speak, so a long
  dictation is ready almost at once when you let go, but it uses roughly seven times the CPU of the
  default while you speak. The text is **still inserted after you let go**: typing while you hold a
  shortcut that contains Ctrl or Alt makes GNOME think those keys were released, which ended the hold
  in the middle of a sentence when per-sentence insertion was tried. Changing language during a live
  dictation takes effect on the next one. Where the not-final words are shown is limited: Linux uses
  the tray tooltip, which GNOME does not draw (its AppIndicator extension never reads one), so
  nothing shows there; Windows and macOS show nothing yet.
- **Packs other than `hi-mr-ur` are lightly tested** (see [Languages](#languages)).

Models go in `~/.local/share/vanuku-dictate` (or the platform's equivalent); set `VANUKU_DICTATE_DATA` to
put them elsewhere. The binary links `libasound.so.2` at run time, which every desktop distribution
ships. TinyASR itself has no runtime dependencies.

### Sharing Vanuku Dictate

`packaging/linux/` builds five kinds of file; see [its README](packaging/linux/README.md) for how.
**All of them were built and installed in containers, none has been tried on a real desktop**, and the
release workflow that would publish them has never run on GitHub.

| Option                 | What the other person does                                                  | Built and tested here                                                                 |
| ---------------------- | --------------------------------------------------------------------------- | ------------------------------------------------------------------------------------- |
| **Tarball**            | Unpack, run `./install.sh` (per user, no sudo), then `vanuku-dictate setup` | Installed and removed on Debian 12                                                    |
| **`.deb`**             | `sudo apt install ./vanuku-dictate_*.deb`                                   | Installed and removed on Debian 12                                                    |
| **`.rpm`**             | `sudo dnf install ./vanuku-dictate-*.rpm`                                   | Installed and removed on Fedora 44                                                    |
| **AppImage**           | Make it executable and run it                                               | Ran with `--appimage-extract-and-run`; FUSE mount not tried                           |
| **Flatpak**            | `flatpak install` the `.flatpak` file                                       | Built with `flatpak-builder`; ran `--version` and `doctor` only, no shortcut or paste |
| **Source**             | Install Rust 1.89 and ALSA headers, `cargo build --release`                 | The normal development path                                                           |
| **Windows**, **macOS** | A `.zip` (Windows, in the release workflow) or `build-app.sh` (macOS)       | Neither has been run                                                                  |

The Linux binary is built on Ubuntu 22.04 and needs **glibc 2.34 or newer** and `libasound.so.2`.
Each package ships `NOTICE.txt` (TinyASR, Silero VAD and the training-data credit) and the licence
texts of the Rust dependencies. The 32 MB language model is **downloaded on first run**
(checksum-verified), not shipped inside the file. A release carries a `SHA256SUMS` file.

Known gaps: the `.deb` maintainer field is a placeholder, the Flatpak and AppImage have never run on a
desktop (sandbox permissions, start at login through the Background portal, and the tray name are
unverified), nothing is signed, and the generated third-party licence file has a few crates that its
generator flagged as low confidence and that should be read before a public release.

### Windows (compiles, never run)

The Windows backend was written without a Windows machine, so **nothing about it has been run**. It
passes `cargo check` and `clippy` for `x86_64-pc-windows-gnu` and links into a 4.9 MB `.exe`; the
shortcut parsing, the key-chord logic and the text-to-keystrokes conversion are unit-tested on Linux.
Everything that touches Windows is unverified: the keyboard hook, `SendInput` typing, the tray, the
registry autostart, and microphone capture.

How it differs: shortcuts use a low-level keyboard hook, which reports releases reliably (no
watchdog); text is typed as Unicode keystrokes, so the clipboard is not touched and `paste` and
`restore_clipboard` do not apply. Typing into an administrator window fails unless Vanuku Dictate is
also run as administrator. The config is `%APPDATA%\vanuku-dictate\config.toml`, and `setup --autostart`
adds a `Run` registry value. To try it, build with `cargo build --release` on Windows, or
cross-compile with `--target x86_64-pc-windows-gnu`, then run `vanuku-dictate setup` and `vanuku-dictate
doctor`. Please report what breaks.

### macOS (compiles, never run)

The macOS backend (`src/macos/`) was written on Linux and has **never run on a Mac**. For both Apple
targets it passes `clippy` with the microphone (`cpal`) and download (`ureq`) layers replaced by
stand-ins, because those need the macOS SDK; so those two files and the final link are unchecked.
Its pure logic (key-code mapping, Unicode chunking) is unit-tested on Linux. CI has a `macos-latest`
job that has never run.

How it works: a `CGEventTap` sees the shortcuts, text is typed as Unicode keystrokes (the clipboard is
not touched), the menu-bar item has a language menu and Quit, notifications use `osascript`, and
`autostart` writes a LaunchAgent. `packaging/macos/build-app.sh` makes a small `.app` bundle with the
microphone usage text. You need to grant **Microphone**, **Accessibility** (to type, and to stop the
shortcut key reaching the app) and **Input Monitoring** (to see the keys without Accessibility);
the permissions attach to whichever program asked, so run from a terminal and you must tick the
terminal. The bundle is signed ad hoc and not notarized, so a downloaded copy needs
`xattr -dr com.apple.quarantine`. Ctrl+Option+Space is also macOS's next-input-source shortcut and
whether the tap overrides it is untested. Details are in [packaging/macos/README.md](packaging/macos/README.md).

The `apps/*` npm workspace glob matches this folder, but npm ignores directories without a
`package.json`, so adding it does not affect the web build.
