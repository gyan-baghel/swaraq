# Whisper

A private, local-first voice-to-text desktop app. Press the mic, speak, get a transcript.
Audio never leaves your machine — transcription runs on-device via NVIDIA
[Nemotron](https://huggingface.co/nvidia/nemotron-speech-streaming-en-0.6b) and
[Parakeet](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) ASR models, executed through
ONNX Runtime by [parakeet-rs](https://crates.io/crates/parakeet-rs).

Built with Tauri 2, React 19, Vite and Tailwind 4.

> The app is still named "Whisper" from its original scaffold; it no longer uses OpenAI Whisper.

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
(`~/.local/share/com.gyanendra.whisper/models` on Linux).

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
not the MIT/Apache terms of this repository. They are fetched at runtime rather than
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
cargo run --example smoke -- ~/.local/share/com.gyanendra.whisper/models/nemotron-en-int4 /tmp/s.f32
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

## Typing into other applications (Linux)

Dictation types transcripts into whatever window has focus. On Linux that goes through
`/dev/uinput`, which injects below the compositor — so it reaches every window on both
Wayland and X11, including Chromium-based browsers and terminals, and it never raises a
permission dialog.

The device is root-owned until granted, so the app asks **once**. Settings → Dictation shows
what is missing and offers **Grant input access**, which runs a small script behind a single
authentication prompt (the script is shown in full before you approve it). It adds a udev
rule tagging the device `uaccess`, so systemd-logind attaches an ACL to your session — there
is **no group to join and no need to log out**.

To undo it:

```bash
sudo rm /etc/udev/rules.d/70-whisper-uinput.rules /etc/modules-load.d/whisper-uinput.conf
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

## Keyboard

`Ctrl/Cmd + Shift + Space` — start or stop recording.
