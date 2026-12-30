# Swaraq

_स्वर (swara) — voice, tone._

**Swaraq Lite** is a small, private dictation tool for **Hindi, Marathi and Urdu**. Hold a key,
speak, release, and the text is pasted into the window you are in. Audio never leaves your machine:
recognition runs on-device with Telegram's [TinyASR](https://github.com/dkaraush/tinyasr) model.

It is a single native Rust binary of about 7 MB, plus a 32 MB language pack that is downloaded once
and checked against a fixed checksum. It uses about 120 MB of memory and recognises a short sentence
in well under half a second.

> **Status.** Usable on **Linux (GNOME on Wayland)**, where it has been tested by the owner. A
> **Windows** backend compiles but has never been run. There is **no macOS** version. Read
> [apps/lite/README.md](apps/lite/README.md) for how to install it, the shortcuts, the settings and
> the known limits.

## Repository

| Folder                 | What it is                                                         |
| ---------------------- | ------------------------------------------------------------------ |
| [apps/lite](apps/lite) | Swaraq Lite: the app (Rust, its own Cargo workspace), docs, spikes |
| [apps/web](apps/web)   | The marketing and privacy site (Astro)                             |

The earlier Tauri desktop app (`apps/desktop`: Nemotron, Parakeet and SraVaani models, English, a
settings window) was removed from the tree. It is still in the git history; see
[CHANGELOG.md](CHANGELOG.md).

## Quick start (Linux)

Needs Rust 1.89 or newer and the ALSA headers (`alsa-lib-devel` on Fedora, `libasound2-dev` on
Debian and Ubuntu).

```bash
cd apps/lite
cargo build --release
./target/release/swaraq-lite setup      # model, desktop entry, permissions (asks first)
./target/release/swaraq-lite start      # runs in the background
```

Then hold **Ctrl+Alt+Space**, speak, and release. `swaraq-lite doctor` checks that everything is in
place. The full guide, including running without a terminal and sharing the app, is in
[apps/lite/README.md](apps/lite/README.md).

## Development

| Command                                      | Purpose                       |
| -------------------------------------------- | ----------------------------- |
| `cd apps/lite && cargo test --lib`           | Unit tests of the app         |
| `cd apps/lite && cargo clippy --all-targets` | Lints (CI uses `-D warnings`) |
| `npm install && npm run build`               | Build the website             |
| `npm run dev`                                | Website dev server            |

Design, decisions and measurements are in [apps/lite/docs/Architecture.md](apps/lite/docs/Architecture.md);
ideas that are not adopted are in [apps/lite/docs/Improvements.md](apps/lite/docs/Improvements.md).

## License

The source code is MIT licensed; see [LICENSE](LICENSE).

The speech model is **not** covered by it. TinyASR's code and weights are Apache-2.0, the bundled
Silero VAD is MIT, and the training-data credit (YODAS v3, CC BY 3.0) must travel with any
redistribution. Everything third-party, including every dependency's licence, is listed in
[THIRD_PARTY.md](THIRD_PARTY.md).

Security reports: see [SECURITY.md](SECURITY.md).
