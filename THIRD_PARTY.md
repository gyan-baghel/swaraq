# Third-party notices

Swaraq bundles or depends on the software below. Every licence here was read
from the dependency's own metadata — npm `package.json`, crate `Cargo.toml`, or
the licence file shipped with the asset — rather than assumed.

## Speech models — licensed separately

Model weights are **not** covered by Swaraq's licence. They are downloaded at
runtime rather than redistributed here, and using them means accepting their
provider's terms.

| Component | Licence |
| --- | --- |
| NVIDIA Nemotron speech models | [NVIDIA Open Model License][nvidia] |
| NVIDIA Parakeet speech models | [NVIDIA Open Model License][nvidia] |
| [SraVaani 0.5 Live](https://huggingface.co/ARTPARK-IISc/SraVaani-0.5-live) (ARTPARK-IISc) | MIT |
| [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) models (Telegram) | Apache-2.0 |
| [Silero VAD](https://github.com/snakers4/silero-vad), shipped inside the TinyASR pack | MIT |

[nvidia]: https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/

The app states this at the point of download, in Settings → Transcription, and
again in Settings → About.

## Runtime and application

| Component | Licence | Role |
| --- | --- | --- |
| [parakeet-rs](https://crates.io/crates/parakeet-rs) | MIT OR Apache-2.0 | Runs the speech models |
| [ort](https://crates.io/crates/ort) (ONNX Runtime bindings) | MIT OR Apache-2.0 | Model execution |
| [tinyasr](https://github.com/dkaraush/tinyasr) (vendored in `apps/desktop/src-tauri/vendor/tinyasr`; the crates.io 0.1.0 release is GPL-3.0-or-later) | Apache-2.0 | Runs the TinyASR models |
| [Tauri](https://tauri.app) | Apache-2.0 OR MIT | Desktop framework |
| [React](https://react.dev) | MIT | User interface |
| [React Router](https://reactrouter.com) | MIT | Routing |
| [Tailwind CSS](https://tailwindcss.com) | MIT | Styling |
| [Lucide](https://lucide.dev) | ISC | Icons |
| [Astro](https://astro.build) | MIT | Marketing site |

## Bundled assets

| Asset | Licence |
| --- | --- |
| [Figtree](https://github.com/erikdkennedy/figtree) typeface | [SIL Open Font License 1.1](apps/desktop/public/fonts/Figtree/OFL.txt) |

The SIL Open Font License requires its text to travel with the font. A copy
ships alongside the font files in both `apps/desktop/public/fonts/Figtree/` and
`apps/web/public/fonts/Figtree/`.
