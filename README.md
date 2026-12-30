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
| Nemotron EN (int4)         | 662 MB   | compact streaming model                                |
| Nemotron EN (fp32)         | 2.5 GB   | full precision                                   |
| Nemotron 3.5 multilingual  | 2.6 GB   | 40 language locales, selectable or auto-detected |
| Parakeet Unified EN (int8) | 663 MB   | offline + streaming English                      |
| Parakeet TDT v3            | 2.5 GB   | 25 languages, auto-detect                        |
| Parakeet 110M CTC (int8) | 132 MB | English, final-on-stop; reuses existing downloads |
| SraVaani 0.5 Live (int8) | 659 MB | Hindi, Bengali, Gujarati, Kannada, Malayalam, Marathi, Punjabi, Tamil, Telugu; live partials |
| TinyASR Hindi, Marathi, Urdu (int4) | 34 MB | one of Hindi, Marathi or Urdu per dictation (pick it in Transcription settings); live partials |

Nemotron and Parakeet weights are covered by the
[NVIDIA Open Model License](https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/),
not the MIT terms of this repository. They are fetched at runtime rather than
redistributed here.

SraVaani 0.5 Live is ARTPARK-IISc's model, released under MIT. Its own repository
is gated and ships TorchScript, so Swaraq downloads a community ONNX conversion
([mobilebytesensei](https://huggingface.co/mobilebytesensei/betterflow-sravaani-streaming-onnx))
pinned to a specific commit and verified by SHA-256 before use. It transcribes
code-switched speech as spoken and can occasionally write a language in a
neighbouring script. It needs about 1.5 GB of memory while loaded.

TinyASR is Telegram's on-device speech model, released under Apache-2.0 (code and
weights). Swaraq downloads the `hi-mr-ur` pack and a Silero VAD (MIT) from
[TelegramMessenger/TinyASR](https://huggingface.co/TelegramMessenger/TinyASR),
pinned to a commit and verified by SHA-256, and runs it with the `tinyasr` crate,
vendored under `apps/desktop/src-tauri/vendor/tinyasr` (the crates.io 0.1.0 release
predates the move from GPL-3.0 to Apache-2.0 and must not be used). It recognizes one language per dictation; set
it under Settings → Transcription. Auto-detect is not offered because a live session
needs its language before the first word.

The compact CTC export is provided by [Entropora](https://huggingface.co/entropora/parakeet-ctc-110m-int8) under CC-BY-4.0, with attribution to NVIDIA and the sherpa-onnx export.

Each dictation session owns its model. Changes in settings apply to the next session.

## Scripts

Run from the repo root; they fan out across the npm workspaces.

| Command             | Purpose                                 |
| ------------------- | --------------------------------------- |
| `npm run dev`       | Vite dev server only (no native shell)  |
| `npm run tauri dev` | full desktop app with hot reload        |
| `npm run build`     | typecheck and build the frontend bundle |
| `npm run typecheck` | `tsc --noEmit`                          |
| `npm run format`    | Prettier write                          |

Backend compilation: `cargo check --manifest-path apps/desktop/src-tauri/Cargo.toml`.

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
