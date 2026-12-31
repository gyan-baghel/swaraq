# Vanuku Dictate

_Offline dictation in Hindi, Marathi and Urdu._

**Vanuku Dictate** is a small, private dictation tool for **Hindi, Marathi and Urdu**. Hold a key,
speak, release, and the text is pasted into the window you are in. Audio never leaves your machine:
recognition runs on-device with Telegram's [TinyASR](https://github.com/dkaraush/tinyasr) model.

It is a single native Rust binary of about 7 MB, plus a 32 MB language pack that is downloaded once
and checked against a fixed checksum. It uses about 120 MB of memory and recognises a short sentence
in well under half a second.

> **Status.** Usable on **Linux (GNOME on Wayland)**, where it has been tested by the owner. A
> **Windows** and **macOS** backends compile but have never been run. Linux packages
> (tarball, `.deb`, `.rpm`, AppImage, Flatpak) were built in containers only. Read
> [apps/lite/README.md](apps/lite/README.md) for how to install it, the shortcuts, the settings and
> the known limits.

## Repository

| Folder                 | What it is                                                                  |
| ---------------------- | --------------------------------------------------------------------------- |
| [apps/lite](apps/lite) | Vanuku Dictate: the app (Rust, its own Cargo workspace) and its design docs |
| [apps/web](apps/web)   | The marketing and privacy site (Astro)                                      |
| [docs](docs)           | Repository-level notes: changelog and security policy                       |

The earlier Tauri desktop app (`apps/desktop`: Nemotron, Parakeet and SraVaani models, English, a
settings window) was removed from the tree. It is still in the git history; see
[docs/CHANGELOG.md](docs/CHANGELOG.md).

## Quick start (Linux)

Needs Rust 1.89 or newer and the ALSA headers (`alsa-lib-devel` on Fedora, `libasound2-dev` on
Debian and Ubuntu).

```bash
cd apps/lite
cargo build --release
./target/release/vanuku-dictate setup      # model, desktop entry, permissions (asks first)
./target/release/vanuku-dictate start      # runs in the background
```

Then hold **Ctrl+Alt+Space**, speak, and release. `vanuku-dictate doctor` checks that everything is in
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

The source code is declared MIT in `apps/lite/Cargo.toml` and the `package.json` files; there is no
licence text file in the repository at the moment. This is an engineering summary, not legal
advice. Licences below were read from each dependency's own metadata (`cargo metadata`, npm
`package.json`, or the licence file shipped with the asset), not assumed.

**Speech model, licensed separately.** The model files are not in this repository. They are
downloaded at runtime (by default the `hi-mr-ur` pack, about 32 MB; 38 packs exist), pinned to a fixed upstream commit and
checked against a SHA-256 before use.

| Component                                                                                                           | Licence    |
| ------------------------------------------------------------------------------------------------------------------- | ---------- |
| [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) models (Telegram), all packs                            | Apache-2.0 |
| [Silero VAD](https://github.com/snakers4/silero-vad), shipped inside the TinyASR download                           | MIT        |
| [tinyasr](https://github.com/dkaraush/tinyasr) inference library, vendored unmodified in `apps/lite/vendor/tinyasr` | Apache-2.0 |

**Training-data credit.** Upstream states the TinyASR models were trained primarily on
[YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (ESPnet), a corpus of Creative
Commons-licensed YouTube audio under [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). That
credit must travel with any redistribution of the models; see the dataset card and upstream's README.

The crates.io release of `tinyasr` (0.1.0) predates the move from GPL-3.0 to Apache-2.0 and must not
be used, which is why the source is vendored from a commit on or after `ded454f`.

**Rust dependencies** (`apps/lite`, 211 crates in the tree, almost all `MIT OR Apache-2.0`). The
direct ones: `cpal` (Apache-2.0), `rubato` and `audioadapter-buffers` (MIT OR Apache-2.0), `hound`
(Apache-2.0), `ureq` and `rustls` (MIT OR Apache-2.0; Apache-2.0 OR ISC OR MIT), `zbus` on Linux
(MIT), `windows-sys` on Windows (MIT OR Apache-2.0), and `sha2`, `flate2`, `serde`, `toml`, `log`,
`thiserror`, `dirs` (all MIT OR Apache-2.0). Worth knowing: `ring` is `Apache-2.0 AND ISC`;
`webpki-roots` (root certificates, data) is CDLA-Permissive-2.0; `option-ext`, pulled in by `dirs`,
is **MPL-2.0**, a file-level licence satisfied by leaving that crate unmodified; and `r-efi` offers an
LGPL option beside MIT and Apache-2.0, of which we use MIT.

**Website** (`apps/web`): Astro (MIT), Tailwind CSS (MIT) and Lucide icons (ISC). The
[Figtree](https://github.com/erikdkennedy/figtree) typeface is under the
[SIL Open Font License 1.1](apps/web/public/fonts/Figtree/OFL.txt), whose text ships beside the font
files in `apps/web/public/fonts/Figtree/`.

Security reports: see [docs/SECURITY.md](docs/SECURITY.md).
