# Swaraq Lite

_A very small, native, private dictation tool. Hold a key, speak, release — the words appear where your cursor is._

> **Status: usable on Linux (GNOME on Wayland). A Windows version compiles but has never been run;
> macOS is not built.** On GNOME you hold a key, speak Hindi, release, and the text is pasted where
> your cursor is. That was tested by the project owner on one machine, including the terminal
> shortcut, clipboard restore, the cancel key and the language key. The tray icon was tested only
> against a stand-in tray host, because plain GNOME shows no tray. See [Try it](#try-it),
> [Known limits](#known-limits) and [Windows](#windows-compiles-never-run).
> [Architecture.md](Architecture.md) describes the whole design and the milestones. "Swaraq Lite"
> is a working name.

## What this is

Swaraq Lite is a second app in this repository, next to the Tauri-based [desktop app](../desktop).
It does the same job — on-device dictation into any window — with one deliberate constraint:

**It uses [TinyASR](https://github.com/dkaraush/tinyasr) as its only speech engine, and is a single
native Rust binary.**

|              | Swaraq (`apps/desktop`)                                | Swaraq Lite (`apps/lite`)                                  |
| ------------ | ------------------------------------------------------ | ---------------------------------------------------------- |
| Shell        | Tauri 2 + a webview (WebKitGTK, WebView2, WKWebView)   | None. Tray icon and hotkey; an optional tiny overlay later |
| UI           | React 19, Vite, Tailwind                               | Config file and tray menu                                  |
| Inference    | ONNX Runtime (`ort`) via `parakeet-rs`, several models | TinyASR's own runtime, one engine                          |
| Model size   | 132 MB to 2.6 GB                                       | 30–38 MiB per language pack                                |
| Build needs  | Node, Rust, system webview libraries                   | Rust                                                       |
| Hold-to-talk | Linux only today                                       | Linux first, then Windows and macOS                        |

The goal is not to replace the desktop app. It is the smallest thing that does the job well, for
people who want dictation without a browser engine in the process.

**It is independent of the other apps.** It is its own Cargo workspace with its own `Cargo.lock` and
its own vendored copy of TinyASR (`vendor/tinyasr`), and nothing outside `apps/lite` is a
dependency. It builds with `cargo build` from this folder alone. See
[Architecture.md](Architecture.md#reuse-from-the-desktop-app).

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
   problems we name up front in [Architecture.md](Architecture.md), not details to discover late.

### Non-goals

- A settings GUI, history browser or onboarding wizard. Configuration is a TOML file plus a tray menu.
- Any other speech engine. If a model is not TinyASR, it belongs in the desktop app.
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
as you speak. Details and trade-offs are in [Architecture.md](Architecture.md#decoding-modes).

## Tech stack

| Concern                           | Choice                                                                                                  | Why                                                                                  |
| --------------------------------- | ------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------ |
| Language                          | Rust, edition 2024 (stable ≥ 1.85)                                                                      | TinyASR is edition 2024; one toolchain, one binary                                   |
| Speech recognition                | `tinyasr`, vendored                                                                                     | Zero dependencies, Apache-2.0 at the pinned commit                                   |
| Audio capture                     | `cpal`                                                                                                  | The same crate the desktop app already uses and has tested                           |
| Resampling                        | `rubato`                                                                                                | Same; pure Rust                                                                      |
| Hotkey, Linux                     | `evdev`                                                                                                 | Sees key release on Wayland and X11 alike, below the compositor                      |
| Hotkey, Windows and macOS         | Native hook / event tap (to be chosen)                                                                  | Neither can report key release through a normal shortcut API                         |
| Text insertion, Linux             | The RemoteDesktop and Clipboard portals (set the clipboard, send Ctrl+V); `/dev/uinput` as the fallback | Spiked on GNOME: works for Hindi, Marathi and Urdu, and the permission is remembered |
| Text insertion, Windows and macOS | `enigo`                                                                                                 | Types Unicode directly; already used by the desktop app                              |
| Clipboard                         | `arboard`                                                                                               | Fallback and paste path                                                              |
| Tray                              | `ksni` on Linux, `tray-icon` on Windows and macOS (candidates)                                          | Avoids pulling GTK into a lightweight Linux build                                    |
| Model download                    | A small blocking HTTP client with rustls, plus `sha2` and `flate2`                                      | Pinned revision, checksum, gunzip; no async runtime                                  |
| Config                            | `serde` + `toml`                                                                                        | A human-editable file                                                                |
| Concurrency                       | Plain threads and channels                                                                              | No async runtime is needed                                                           |

The reasoning behind each row, including the alternatives rejected, is in
[Architecture.md](Architecture.md#technology-choices). Candidates are marked as candidates there;
only the crates the desktop app already uses are pinned to known-working versions.

## Languages

TinyASR ships **language packs**, not single-language models, and a session recognizes **exactly
one** language chosen from the pack. A pack is one file, so you download only what you need.

| Pack                | Languages                                           | Size     |
| ------------------- | --------------------------------------------------- | -------- |
| `hi-mr-ur`          | Hindi, Marathi, Urdu                                | 30.4 MiB |
| `ta-te-kn-ml`       | Tamil, Telugu, Kannada, Malayalam                   | 37.0 MiB |
| `gu-bn-pa-si-or-as` | Gujarati, Bengali, Punjabi, Sinhala, Odia, Assamese | 36.5 MiB |
| `bn`                | Bengali                                             | 34.2 MiB |
| `en-es-it-pt`       | English, Spanish, Italian, Portuguese               | 30.7 MiB |

Sizes are upstream's published figures. The full list of 75 languages is in upstream's README. The
first milestone ships `hi-mr-ur` only; adding a pack means pinning its checksum, which we will
verify before listing it.

**Choosing the language.** There is no auto-detect in a live session, because the language is needed
before the first word. The default is a language in the config file. TinyASR has a separate 4 MiB
language-ID model that could pick one from the first second of speech; whether to use it is an open
question in the architecture.

## Platform support

|                          | Linux                                 | Windows                 | macOS                                   |
| ------------------------ | ------------------------------------- | ----------------------- | --------------------------------------- |
| Development target       | **first**                             | second                  | third                                   |
| Hold-to-talk             | `evdev` (one-time input-device grant) | low-level keyboard hook | event tap (Input Monitoring permission) |
| Typing Latin text        | portal or `uinput`                    | `SendInput`             | CGEvent                                 |
| Typing Hindi, Urdu, etc. | open problem, see Architecture        | Unicode `SendInput`     | CGEvent Unicode string                  |
| Tray                     | StatusNotifierItem                    | Shell notify icon       | Menu bar item                           |

What exists today: Linux uses the **portals** (GlobalShortcuts, RemoteDesktop, Clipboard), not
`evdev`; the table above is the original plan. Linux on GNOME Wayland is tested. Windows is written
and compiles, but has never been run. macOS is not written: it cannot even be compiled here, and code
that nobody can build or run is worse than none.

## Licensing

- **Swaraq Lite** is MIT, like the rest of the repository.
- **TinyASR code and models** are Apache-2.0 from upstream commit `ded454f` (2026-12-29) onward; we
  vendor `c2e03f2`, which is after it. Apache-2.0 requires keeping the licence text with the source;
  the vendored copy does that.
- **Do not use the crates.io `tinyasr` 0.1.0 release.** It is GPL-3.0-or-later. Upstream relicensed
  to Apache-2.0 afterwards and, at the time of writing, has not published a new release.
- **Do not add `tinyasr` as a git dependency.** Upstream's repository holds every language pack and
  is about 2 GB; cargo would clone all of it. Vendor the source instead.
- **Silero VAD**, which ships with the models, is MIT.
- TinyASR's training data includes YODAS v3, which is CC BY 3.0. Upstream points to the dataset card
  for attribution, and we will carry that attribution in `THIRD_PARTY.md`.

This is an engineering summary, not legal advice.

## Roadmap

| Milestone           | Outcome                                                                                                                                                                                      |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **M0 Foundations**  | Cargo project, model download with checksum, `transcribe file.wav` prints text, `bench` reports speed and memory                                                                             |
| **M1 Microphone**   | Record from the mic and transcribe on release, from the command line                                                                                                                         |
| **M2 Linux daemon** | **Built and used on GNOME Wayland:** hold-to-talk, paste, clipboard restore, terminal shortcut, cancel key, language key, tray icon, config, `setup`, `doctor`. Not yet: KDE and X11 testing |
| **M3 Live mode**    | Streaming commits and an optional partial-text overlay                                                                                                                                       |
| **M4 Windows**      | **Written, compiles, never run:** keyboard hook, Unicode typing, tray, autostart                                                                                                             |
| **M5 macOS**        | Event tap, Accessibility and Input Monitoring                                                                                                                                                |
| **M6 Release**      | CI for three platforms, a binary-size gate, packages                                                                                                                                         |

Acceptance criteria for each are in [Architecture.md](Architecture.md#milestones-and-acceptance).

Ideas beyond this roadmap, none of them approved, are collected in
[Improvements.md](Improvements.md).

## Repository layout

```
apps/lite/
├── README.md          this file
├── Architecture.md    design, decisions, risks, milestones
├── Improvements.md    backlog of ideas, none adopted
├── Cargo.toml         its own workspace root; no dependency outside this folder
├── Cargo.lock
├── rust-toolchain.toml
├── vendor/tinyasr/    Telegram's TinyASR, unmodified, with VENDORED.md
└── src/               what exists today is listed in Architecture.md
```

## Try it

Needs Rust 1.89 or newer, plus the ALSA development files (`alsa-lib-devel` on Fedora,
`libasound2-dev` on Debian and Ubuntu). From this folder:

```sh
cargo build --release
./target/release/swaraq-lite setup      # one-time: model, desktop entry, permissions
./target/release/swaraq-lite run        # start the dictation daemon
```

`setup` asks before each step and shows what it does: it writes a config file, downloads the Hindi,
Marathi and Urdu pack (about 32 MiB, checksum-verified), installs a `.desktop` entry that GNOME needs
to identify the app, and asks the desktop for two permissions (global shortcuts and keyboard
control). GNOME shows a dialog for each; approve both and the app remembers them. Add `--yes` to skip
the questions, and `--autostart` to start at login.

The shortcuts (all are suggestions: GNOME keeps whichever trigger you approved, and you can change
them in Settings, Keyboard, Shortcuts):

| Keys                          | What it does                                                        |
| ----------------------------- | ------------------------------------------------------------------- |
| Hold **Ctrl+Alt+Space**       | Speak; on release the text is pasted with Ctrl+V                    |
| Hold **Ctrl+Alt+Shift+Space** | Same, but pastes with Ctrl+Shift+V, for terminals                   |
| **Ctrl+Alt+Esc**              | Cancel: drop the recording, or the dictation still being recognised |
| **Ctrl+Alt+L**                | Next language (Hindi, Marathi, Urdu); the choice is remembered      |

The text goes through the clipboard, then your previous clipboard text is put back.

A **status icon** with a language menu and Quit is published where the desktop has a tray. Plain
GNOME has none: it needs the AppIndicator extension, and `doctor` tells you whether a tray host is
running. Without one, everything else works the same.

Other commands:

```sh
swaraq-lite doctor                          # checks the session, permissions, microphone, key repeat
swaraq-lite insert-test                     # pastes a sample Hindi sentence after a countdown
swaraq-lite run --language mr               # Marathi for this run only (hi, mr, ur)
swaraq-lite models list | install | remove
swaraq-lite transcribe clip.wav [--language mr]
swaraq-lite bench clip.wav                  # load time, real-time factor, peak memory
swaraq-lite devices                         # list microphones
swaraq-lite record --save last.wav          # speak, press Enter, read the text
```

### Running it without a terminal

You do not need a terminal after `setup`:

- **Start it from the app menu:** `setup` installs a "Swaraq Lite" entry, so press Super and type
  "Swaraq". Launching it again while it runs does nothing (it says it is already running).
- **Start it from a terminal and keep the terminal free:** `swaraq-lite start` runs the daemon in the
  background and returns at once. Closing the window or pressing Ctrl+C afterwards does not stop it.
  (`swaraq-lite run` is the foreground version: it keeps the terminal and prints the log, which is
  useful when something is wrong.)
- **Start it at login:** `swaraq-lite autostart on` (and `off` to undo). `setup --autostart` does the
  same.
- **Stop it:** choose Quit from the tray menu, or run `swaraq-lite stop`.
- **Logs:** with no terminal they go to `~/.local/state/swaraq-lite/swaraq-lite.log` (restarted when
  it passes 1 MiB). In a terminal they print there; set `SWARAQ_LOG=debug` to see the recognised text
  (it is never logged at the default level). `doctor` shows whether it is running and where the log is.

### Settings

`~/.config/swaraq-lite/config.toml` (override with `SWARAQ_LITE_CONFIG`) is written by `setup` with
every option commented:

| Option              | Default                | Meaning                                                                         |
| ------------------- | ---------------------- | ------------------------------------------------------------------------------- |
| `pack`              | `hi-mr-ur`             | Which model pack to use                                                         |
| `language`          | `hi`                   | `hi`, `mr` or `ur`                                                              |
| `trigger`           | `CTRL+ALT+space`       | Suggested shortcut; the desktop may keep another one you approved               |
| `paste`             | `ctrl+v`               | Use `ctrl+shift+v` for terminals                                                |
| `min_hold_ms`       | `300`                  | Holds shorter than this are treated as accidental taps and discarded            |
| `max_seconds`       | `120`                  | Longest single dictation                                                        |
| `terminal_trigger`  | `CTRL+ALT+SHIFT+space` | Second shortcut that pastes with Ctrl+Shift+V, for terminals; `""` turns it off |
| `restore_clipboard` | `true`                 | Put the previous clipboard text back after pasting                              |
| `cancel_trigger`    | `CTRL+ALT+Escape`      | Cancels the dictation in progress; `""` turns it off                            |
| `language_trigger`  | `CTRL+ALT+L`           | Switches to the next language; `""` turns it off                                |
| `tray`              | `true`                 | Publish the status icon, where the desktop has a tray                           |
| `paste_delay_ms`    | `100`                  | Wait between setting the clipboard and pressing Ctrl+V                          |
| `notifications`     | `true`                 | Desktop notifications for errors and a missing model                            |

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
- No macOS.

Models go in `~/.local/share/swaraq-lite` (or the platform's equivalent); set `SWARAQ_LITE_DATA` to
put them elsewhere. The binary links `libasound.so.2` at run time, which every desktop distribution
ships. TinyASR itself has no runtime dependencies.

### Sharing Swaraq Lite

There is no installer yet. Today a person gets it by building it (Rust 1.89, ALSA headers) and
running `swaraq-lite setup`, which is not something to ask of most people. The realistic options,
from least to most work:

| Option                               | What the other person does                                                                  | What it needs from us                                                                                              | Reaches                                                                                   |
| ------------------------------------ | ------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------- |
| **Source** (today)                   | Install Rust and `alsa-lib-devel`, `cargo build --release`, run `setup`                     | Nothing                                                                                                            | Developers only                                                                           |
| **Binary tarball plus `install.sh`** | Download, unpack, run the script; it copies the binary to `~/.local/bin`, then runs `setup` | A release build in an _old_ distribution (so it runs on newer ones), the script, checksums                         | Most Linux desktops with `libasound2` (about a day's work)                                |
| **AppImage**                         | Download one file, make it executable, run `setup`                                          | Packaging, and a decision about where the desktop entry points (the portals need an installed `.desktop`)          | Most Linux desktops                                                                       |
| **`.deb` and `.rpm`**                | `sudo dnf/apt install ./swaraq-lite...`; the package installs the desktop entry             | `cargo-deb` and `cargo-generate-rpm` metadata, one package per distro family                                       | Fedora, Ubuntu, Debian and relatives                                                      |
| **Flatpak**                          | Install from a file or Flathub                                                              | A manifest and a test that the shortcut and keyboard portals work inside the sandbox; Flathub review               | Every desktop Linux, with the best fit for GNOME, but it is the most work and is untested |
| **Windows `.exe` or installer**      | Run the installer                                                                           | Someone to run and fix the Windows build first (it has never been run), then an installer and ideally code signing | Windows users                                                                             |
| **macOS app**                        | n/a                                                                                         | The macOS backend, which does not exist                                                                            | n/a                                                                                       |

What every option shares: the 32 MB language model is **downloaded on first run** (checksum-verified),
not shipped inside the file, so the program itself is about 7 MB. The TinyASR and Silero licences and
the training-data credit must travel with any release (`THIRD_PARTY.md`, not written yet), and a
release should carry a checksum people can verify. This has been tested only on GNOME 51 on Fedora, so
anything shared beyond that should say so.

My recommendation: a **tarball plus install script** first (a day's work, covers most people), then
**Flatpak** once someone has checked the portals inside the sandbox, and Windows only after it has
been run once.

### Windows (compiles, never run)

The Windows backend was written without a Windows machine, so **nothing about it has been run**. It
passes `cargo check` and `clippy` for `x86_64-pc-windows-gnu` and links into a 4.9 MB `.exe`; the
shortcut parsing, the key-chord logic and the text-to-keystrokes conversion are unit-tested on Linux.
Everything that touches Windows is unverified: the keyboard hook, `SendInput` typing, the tray, the
registry autostart, and microphone capture.

How it differs: shortcuts use a low-level keyboard hook, which reports releases reliably (no
watchdog); text is typed as Unicode keystrokes, so the clipboard is not touched and `paste` and
`restore_clipboard` do not apply. Typing into an administrator window fails unless Swaraq Lite is
also run as administrator. The config is `%APPDATA%\swaraq-lite\config.toml`, and `setup --autostart`
adds a `Run` registry value. To try it, build with `cargo build --release` on Windows, or
cross-compile with `--target x86_64-pc-windows-gnu`, then run `swaraq-lite setup` and `swaraq-lite
doctor`. Please report what breaks.

The `apps/*` npm workspace glob matches this folder, but npm ignores directories without a
`package.json`, so adding it does not affect the web or desktop builds.
