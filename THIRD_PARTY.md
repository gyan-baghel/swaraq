# Third-party notices

Swaraq Lite bundles or depends on the software below. Licences were read from each dependency's own
metadata (`cargo metadata`, npm `package.json`, or the licence file shipped with the asset) rather
than assumed. This is an engineering summary, not legal advice.

## Speech models: licensed separately

Model files are **not** part of this repository and are not covered by its MIT licence. They are
downloaded at runtime (a `hi-mr-ur` pack of about 32 MB), pinned to a fixed upstream commit and
verified against a SHA-256 checksum before use.

| Component                                                                                      | Licence    |
| ---------------------------------------------------------------------------------------------- | ---------- |
| [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) models (Telegram), pack `hi-mr-ur` | Apache-2.0 |
| [Silero VAD](https://github.com/snakers4/silero-vad), shipped inside the TinyASR download      | MIT        |

**Training-data attribution.** Upstream states that the TinyASR models were trained primarily on
[YODAS v3](https://huggingface.co/datasets/espnet/yodas3) (ESPnet), a corpus of Creative
Commons-licensed YouTube audio under
[CC BY 3.0](https://creativecommons.org/licenses/by/3.0/). That credit belongs to anyone who
redistributes the models; see the dataset card and upstream's README for the full attribution.

## Vendored source

| Component                                                                     | Licence    | Where                                                      |
| ----------------------------------------------------------------------------- | ---------- | ---------------------------------------------------------- |
| [tinyasr](https://github.com/dkaraush/tinyasr) (Telegram's inference library) | Apache-2.0 | `apps/lite/vendor/tinyasr`, unmodified, with `VENDORED.md` |

The crates.io release of `tinyasr` (0.1.0) predates the move from GPL-3.0 to Apache-2.0 and must not
be used; that is why the source is vendored from a commit on or after `ded454f`.

## Rust dependencies (apps/lite)

Direct dependencies; the full tree is 211 crates. Almost all are `MIT OR Apache-2.0`.

| Crate                                                                                                                                                                                                       | Licence                                     | Role                                |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------- | ----------------------------------- |
| [cpal](https://crates.io/crates/cpal)                                                                                                                                                                       | Apache-2.0                                  | Microphone capture                  |
| [rubato](https://crates.io/crates/rubato), [audioadapter-buffers](https://crates.io/crates/audioadapter-buffers)                                                                                            | MIT OR Apache-2.0                           | Resampling to 16 kHz                |
| [hound](https://crates.io/crates/hound)                                                                                                                                                                     | Apache-2.0                                  | WAV files                           |
| [ureq](https://crates.io/crates/ureq), [rustls](https://crates.io/crates/rustls)                                                                                                                            | MIT OR Apache-2.0; Apache-2.0 OR ISC OR MIT | HTTPS download of the language pack |
| [ring](https://crates.io/crates/ring)                                                                                                                                                                       | Apache-2.0 AND ISC                          | Cryptography for rustls             |
| [webpki-roots](https://crates.io/crates/webpki-roots)                                                                                                                                                       | CDLA-Permissive-2.0                         | Root certificates (data)            |
| [sha2](https://crates.io/crates/sha2), [flate2](https://crates.io/crates/flate2)                                                                                                                            | MIT OR Apache-2.0                           | Checksums, gunzip                   |
| [zbus](https://crates.io/crates/zbus) (Linux)                                                                                                                                                               | MIT                                         | D-Bus: desktop portals, tray icon   |
| [windows-sys](https://crates.io/crates/windows-sys) (Windows)                                                                                                                                               | MIT OR Apache-2.0                           | Win32 bindings                      |
| [serde](https://crates.io/crates/serde), [toml](https://crates.io/crates/toml), [log](https://crates.io/crates/log), [thiserror](https://crates.io/crates/thiserror), [dirs](https://crates.io/crates/dirs) | MIT OR Apache-2.0                           | Settings, logging, paths            |

Two transitive licences deserve a note: `option-ext` (through `dirs`) is **MPL-2.0**, a file-level
copyleft licence that applies only to that crate's own files and is satisfied by leaving them
unmodified; and `r-efi` offers an LGPL option alongside MIT and Apache-2.0, of which we use MIT.

## Website (apps/web)

| Component                               | Licence | Role                  |
| --------------------------------------- | ------- | --------------------- |
| [Astro](https://astro.build)            | MIT     | Static site generator |
| [Tailwind CSS](https://tailwindcss.com) | MIT     | Styling               |
| [Lucide](https://lucide.dev)            | ISC     | Icons                 |

## Bundled assets

| Asset                                                                 | Licence                                                            |
| --------------------------------------------------------------------- | ------------------------------------------------------------------ |
| [Figtree](https://github.com/erikdkennedy/figtree) typeface (website) | [SIL Open Font License 1.1](apps/web/public/fonts/Figtree/OFL.txt) |

The SIL Open Font License requires its text to travel with the font; a copy ships in
`apps/web/public/fonts/Figtree/`.
