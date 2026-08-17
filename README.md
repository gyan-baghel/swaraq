# Swaraq

_स्वर (swara) — voice, tone._

A private, local-first dictation app. Hold **Right Ctrl**, speak, release — the text is
typed into whatever window you are in. Audio never leaves your machine — transcription runs on-device via NVIDIA
[Nemotron](https://huggingface.co/nvidia/nemotron-speech-streaming-en-0.6b) and
[Parakeet](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) ASR models, executed through
ONNX Runtime by [parakeet-rs](https://crates.io/crates/parakeet-rs).

Built with Tauri 2, React 19, Vite and Tailwind 4.

## Prerequisites

| Requirement       | Notes                                                                            |
| ----------------- | -------------------------------------------------------------------------------- |
| Node ≥ 22         | see `engines` in `package.json`                                                  |
| Rust (stable)     | install via [rustup](https://rustup.rs)                                          |
| Tauri system deps | see [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS |

On Debian/Ubuntu:

```bash
sudo apt install build-essential libwebkit2gtk-4.1-dev librsvg2-dev
```

No cmake, clang or C++ ML toolchain is needed — ONNX Runtime ships as a prebuilt binary that
`ort` downloads and caches on first build.

## Getting started

```bash
npm install
npm run tauri dev
```

Speech models are **not** bundled. On first run the app offers to download the one you have
selected into your platform's app-data directory
(`~/.local/share/com.vanuku.swaraq/models` on Linux).

## Models

| Model                      | Download | Notes                                            |
| -------------------------- | -------- | ------------------------------------------------ |
| **Nemotron EN (int8)**     | 892 MB   | default — best size/quality balance              |
| Nemotron EN (int4)         | 662 MB   | smallest download                                |
| Nemotron EN (fp32)         | 2.5 GB   | full precision                                   |
| Nemotron 3.5 multilingual  | 2.6 GB   | 40 language locales, selectable or auto-detected |
| Parakeet Unified EN (int8) | 663 MB   | offline + streaming English                      |
| Parakeet TDT v3            | 2.5 GB   | 25 languages, auto-detect                        |

Nemotron and Parakeet weights are covered by the
[NVIDIA Open Model License](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/),
not the MIT terms of this repository. They are fetched at runtime rather than
redistributed here.

Only one model is held in memory at a time; switching models in settings unloads the previous one.

## Scripts

Run from the repo root; they fan out across the npm workspaces.

| Command             | Purpose                                 |
| ------------------- | --------------------------------------- |
| `npm run dev`       | Vite dev server only (no native shell)  |
| `npm run tauri dev` | full desktop app with hot reload        |
| `npm run build`     | typecheck and build the frontend bundle |
| `npm test`          | unit tests (vitest)                     |
| `npm run typecheck` | `tsc --noEmit`                          |
| `npm run format`    | Prettier write                          |

Backend tests are `cargo test` inside `apps/desktop/src-tauri`. To exercise a model end to end
without the GUI:

```bash
espeak-ng -w /tmp/s.wav "the quick brown fox jumps over the lazy dog"
ffmpeg -i /tmp/s.wav -ac 1 -ar 16000 -f f32le /tmp/s.f32
cd apps/desktop/src-tauri
cargo run --example smoke -- ~/.local/share/com.vanuku.swaraq/models/nemotron-en-int4 /tmp/s.f32
```

## Layout

```
apps/desktop/
  src/
    services/          16 kHz PCM capture + transcription IPC
    hooks/             persisted settings
  src-tauri/
    src/transcribe.rs  model catalog, downloads, inference
    examples/smoke.rs  headless backend check
```

## Hold to talk

**Hold Right Ctrl, speak, release.** The transcript is typed into whatever window has focus.
There is no toggle and no silence timer — releasing the key is the endpoint.

Right Ctrl is a lone modifier on purpose. The key is read but not swallowed, so it also
reaches the focused window; a modifier types nothing and triggers nothing on its own, which
is the same reasoning behind Wispr Flow's `fn` on macOS.

## Input access (Linux)

Both halves of dictation need a one-time grant, and Settings → Dictation performs it behind a
single authentication prompt. The script is shown in full before you approve it.

| Half     | Device              | Why                                                                                                           |
| -------- | ------------------- | ------------------------------------------------------------------------------------------------------------- |
| Typing   | `/dev/uinput`       | injects below the compositor, so it reaches every window on Wayland and X11 — browsers and terminals included |
| Hold key | `/dev/input/event*` | Wayland gives applications no way to see a key being **released**; reading evdev is the only route            |

Both use udev's `uaccess` tag, so systemd-logind attaches an ACL to your session — **no group
to join and no need to log out**.

> **Reading your keyboard is a real privilege.** logind withholds it by default: its
> `uaccess` rule covers only joysticks, because read access to a keyboard is read access to
> every password typed on the machine. The grant is to your **user account**, so any program
> you run gains the same ability — not just this app. What this app does with it: only Right
> Ctrl is acted on, no other key is stored, logged or counted, and nothing leaves the
> machine. If that trade is not worth it, skip the grant and use the button in the app.

To undo it:

```bash
sudo rm /etc/udev/rules.d/70-swaraq-input.rules /etc/modules-load.d/swaraq-uinput.conf
```

Two limits, and in both cases the transcript is copied to the clipboard with a "press
Ctrl+V" notice rather than typed incorrectly:

- **US QWERTY only.** uinput carries scancodes, which the compositor maps through your
  keyboard layout. Other layouts are detected and refused rather than guessed at.
- **Latin scripts only.** Non-Latin text cannot be expressed as keycodes at all, so
  transcripts from the multilingual model in Hindi, Japanese or Chinese use the clipboard.

Windows and macOS synthesize input instead (`SendInput` and `CGEvent` via enigo) and need no
setup beyond the usual system privacy permission.

## How audio is captured

The recorder opens an `AudioContext` at 16 kHz and reads raw frames from an `AudioWorklet`,
rather than using `MediaRecorder`. The models require 16 kHz mono float PCM, and letting the
browser resample means no codec and no resampler in the pipeline — which also avoids depending
on WebKitGTK's Opus decoding, which varies with the installed GStreamer plugins.

Samples cross the IPC boundary as a raw request body; a 30 s utterance is ~1.9 MB of floats,
which JSON would inflate roughly fivefold.

## Running in the background

Swaraq lives in the system tray. **Closing the window does not quit it** — the hold key has to
keep working while the window is shut, so ✕ hides it and **Quit** is in the tray menu. Clicking
the tray icon brings the window back, as does launching the app again.

The tray menu also offers _Copy last transcript_, so the most recent dictation is reachable
without opening the window.

GNOME has no native tray; Ubuntu provides one through its AppIndicators extension. On a
desktop without a tray host, Swaraq detects that at startup and the close button **quits**
instead — hiding into a tray that is not there would leave a running process with no window
and no way to stop it.

**Start at login** is in Settings and off by default. It is worth turning on if you use
dictation regularly, since the hold key only works while the app is running — but it means a
background process holding the keyboard-read grant from boot, so it is opt-in.

## Keyboard

**Right Ctrl** — hold to dictate into the focused window, release to insert.

The in-app button records to the app's own transcript panel instead, and works without the
input-access grant.

## License

Swaraq's source code is MIT licensed — see [LICENSE](LICENSE).

Speech model weights are **not** covered by it: they are fetched at runtime and
provided by NVIDIA under the [NVIDIA Open Model License][nvidia]. Bundled
third-party components keep their own licences, listed in
[THIRD_PARTY.md](THIRD_PARTY.md).

[nvidia]: https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/

Security reports: see [SECURITY.md](SECURITY.md).
