# Whisper

A private, local-first voice-to-text desktop app. Press the mic, speak, get a transcript.
Audio never leaves your machine — transcription runs on-device via [whisper.cpp](https://github.com/ggerganov/whisper.cpp).

Built with Tauri 2, React 19, Vite and Tailwind 4.

## Prerequisites

| Requirement | Notes |
| --- | --- |
| Node ≥ 22 | see `engines` in `package.json` |
| Rust (stable) | install via [rustup](https://rustup.rs) |
| cmake + a C++ toolchain | needed to build whisper.cpp from source |
| Tauri system deps | see [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS |

On Debian/Ubuntu the native side needs:

```bash
sudo apt install cmake build-essential libwebkit2gtk-4.1-dev librsvg2-dev
```

## Getting started

```bash
npm install
npm run tauri dev
```

The first build compiles whisper.cpp and takes several minutes. Later builds are incremental.

Speech models are **not** bundled — they range from 78 MB to 3.1 GB. The app downloads the
model you select into your platform's app-data directory on first use.

## Scripts

Run from the repo root; they fan out across the npm workspaces.

| Command | Purpose |
| --- | --- |
| `npm run dev` | Vite dev server only (no native shell) |
| `npm run tauri dev` | full desktop app with hot reload |
| `npm run build` | typecheck and build the frontend bundle |
| `npm test` | unit tests (vitest) |
| `npm run typecheck` | `tsc --noEmit` |
| `npm run format` | Prettier write |

## Layout

```
apps/desktop/
  src/                 React UI
    services/          audio capture + transcription IPC
    hooks/             persisted settings
  src-tauri/           Rust: whisper bindings, model downloads
```

## Keyboard

`Ctrl/Cmd + Shift + Space` — start or stop recording.
