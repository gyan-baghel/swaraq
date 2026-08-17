# Changelog

All notable changes to Swaraq are recorded here. This project adheres to
[Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- Transcript history now has its own page, reachable from the title bar, with
  search, day grouping, per-entry copy and delete.
- Appearance settings preview each theme instead of naming it, with a split
  swatch for "System".
- Custom themed select control, replacing the native one whose dropdown ignored
  the app's palette.
- Third-party notices in Settings → About, and the NVIDIA Open Model License is
  now stated before a model download begins.
- `SECURITY.md` and `THIRD_PARTY.md`.

### Changed

- Rebuilt the interface on a neutral graphite palette with semantic design
  tokens; every colour now comes from one place and flips for dark mode.
- Home leads with the hold-to-talk key rather than a microphone button, and
  reports when the model is loading or a transcript is still decoding.
- Settings moved from stacked cards to grouped lists, and every setting gained
  a description.
- The dictation panel (HUD) follows the app's theme; it was previously light in
  every appearance.
- App icon and marketing site rebuilt on the same palette.

### Fixed

- Secondary text failed WCAG AA contrast throughout the app and the site.
- Keyboard focus was invisible on most controls.
- Copying settings, diagnostics and imported preferences gave no confirmation.
- The marketing site advertised the wrong hold key.

### Removed

- A "Live / Dictate" control on the home screen that was never wired to
  anything.
