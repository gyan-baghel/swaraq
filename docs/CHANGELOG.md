# Changelog

All notable changes to Vanuku Dictate are recorded here. This project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Changed

- **The product is now called Vanuku Dictate, and the old name is gone from the tree.** The command
  and crate are `vanuku-dictate`, the app id is `com.vanuku.Dictate`, and the variables are
  `VANUKU_DICTATE_DATA`, `VANUKU_DICTATE_CONFIG` and `VANUKU_DICTATE_LOG`. The web site, the packages
  and the docs use the new name too. Nothing migrates an existing install: its data, settings and
  autostart entry sit under the old name and must be moved by hand. The site URL is still a
  placeholder.

### Removed

- **The Tauri desktop app (`apps/desktop`) has been removed from the tree.** Vanuku Dictate
  (`apps/lite`) is the product in this repository now. What went with it: the Nemotron, Parakeet
  and SraVaani models, English support, the settings window and history, and the Windows and macOS
  desktop builds. The code remains in the git history before the commit that removed it.

### Added

- **Vanuku Dictate** (`apps/lite`): a small, offline dictation tool for Hindi, Marathi and Urdu on
  Telegram's TinyASR, written in Rust as its own Cargo workspace. Hold a key, speak, release, and
  the text is pasted where your cursor is. On Linux (tested on GNOME Wayland) it has a terminal
  shortcut, clipboard restore, a cancel key, a language key and a tray icon; a Windows backend
  compiles but has never been run. See `apps/lite/README.md`.
- **A macOS backend** (`apps/lite/src/macos`): event tap, Unicode typing, menu-bar item, LaunchAgent
  and an `.app` bundle script. It compiles for both Apple targets with stand-ins for the microphone
  and download layers, and has never been run on a Mac.
- **All 38 upstream TinyASR language packs** (English, Spanish, Russian, Arabic, Japanese and more),
  each pinned to an upstream revision with a verified SHA-256, and `--pack` to choose one:
  `vanuku-dictate setup --pack en-es-it-pt`. `vanuku-dictate models` lists them.
- **Linux packages** (`apps/lite/packaging/linux`): a tarball with `install.sh`, a `.deb`, an `.rpm`,
  an AppImage and a Flatpak manifest, plus a tag-triggered release workflow. Built and installed in
  containers; none has been tried on a desktop and the workflow has never run on GitHub.

- **Tray menu redesign (Linux):** a status header with an icon, **Language** and **Mode** drop-downs, Change
  shortcuts… and Quit, each with a symbolic icon of the desktop theme, to match the owner's mock-up
  (`Tray-Menu.svg`). Unit-tested for its shape; not yet seen on the desktop.
- **Change shortcuts… in the tray menu (Linux):** asks the desktop's GlobalShortcuts portal (version 2) to open its
  own shortcut editor. Unit-tested for the menu and the event only; whether GNOME opens an editor is untested.
- **Live mode (experimental, off by default):** `decoding = "live"` in the settings recognises while you
  speak, so little is left to do when you let go (the text is inserted after the release); `transcribe --live` shows what it
  would do for a recording. On Linux the tray menu switches between the two modes and remembers the
  choice. It has not been tried on a desktop. See `apps/lite/docs/Live-mode-plan.md`.

### Fixed

- Linux: when the desktop ends the input session ("Invalid session" when setting the clipboard, seen
  once on GNOME), the daemon restarts itself instead of staying broken until restarted by hand. The
  dictation that hit the error is lost. The restart path has not been triggered on a desktop.
- Linux tray: `WindowId` is an `i32` as the spec says (GNOME logged a type mismatch for each start),
  and the "starting" icon is one that exists in the Adwaita theme.
- The live-text tooltip is documented as not shown on GNOME (its tray extension never reads one).

- Starting on an account with no `~/.cache` directory failed with "No such file or directory"
  while taking the single-instance lock.

### Added in the desktop app, before its removal

- TinyASR (Telegram) for Hindi, Marathi and Urdu: a 34 MB int4 model with live
  partial text that is revised as you speak. Downloads can now be gzipped.
- SraVaani 0.5 Live, an Indian-language streaming model with live partials.
  Downloads are now pinned to a revision and can be verified by SHA-256.
- Transcript history now has its own page, reachable from the title bar, with
  search, day grouping, per-entry copy and delete.
- Appearance settings preview each theme instead of naming it, with a split
  swatch for "System".
- Custom themed select control, replacing the native one whose dropdown ignored
  the app's palette.
- Third-party notices in Settings → About, and the NVIDIA Open Model License is
  now stated before a model download begins.
- `SECURITY.md`; third-party notices (now in the License section of `README.md`).

### Changed in the desktop app, before its removal

- Rebuilt the interface on a neutral graphite palette with semantic design
  tokens; every colour now comes from one place and flips for dark mode.
- Home leads with the hold-to-talk key rather than a microphone button, and
  reports when the model is loading or a transcript is still decoding.
- Settings moved from stacked cards to grouped lists, and every setting gained
  a description.
- The dictation panel (HUD) follows the app's theme; it was previously light in
  every appearance.
- App icon and marketing site rebuilt on the same palette.

### Fixed in the desktop app, before its removal

- Secondary text failed WCAG AA contrast throughout the app and the site.
- Keyboard focus was invisible on most controls.
- Copying settings, diagnostics and imported preferences gave no confirmation.
- The marketing site advertised the wrong hold key.

### Removed in the desktop app, before its removal

- A "Live / Dictate" control on the home screen that was never wired to
  anything.
