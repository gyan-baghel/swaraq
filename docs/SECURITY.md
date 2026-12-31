# Security policy

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report privately through [GitHub Security Advisories][advisories] on this
repository, which lets us discuss and fix the issue before it becomes public.

Please include:

- what an attacker can do, and what access they need to start
- the steps to reproduce it
- the affected version (`vanuku-dictate --version`) and the output of
  `vanuku-dictate doctor`

We aim to acknowledge a report within 7 days and to ship a fix or a mitigation
plan within 30.

<!-- TODO(gyanendra): replace <owner>/<repo> with the real repository path. -->

[advisories]: https://github.com/<owner>/<repo>/security/advisories/new

## Why this project is security-sensitive

Vanuku Dictate needs more privilege than a typical desktop app, and it is worth being
explicit about what that means:

- **It watches for a global shortcut.** Hold-to-talk works in any window. On Linux this goes through
  the desktop's GlobalShortcuts portal, so the desktop asks you once and you can revoke it there; the
  app never reads your keyboard devices. On Windows it installs a low-level keyboard hook, which sees
  every key press, and acts only on its own shortcuts (that backend has never been run).
- **It presses keys in other applications.** On Linux it sets the clipboard and presses paste through
  the RemoteDesktop and Clipboard portals. The permission is saved as a token in a file readable only
  by you. On Windows it types text with `SendInput`.
- **It reads and replaces your clipboard text.** To put your previous text back after pasting, it
  keeps the last text you copied in memory (never on disk, and never text a password manager marks as
  secret).
- **It records the microphone** while the shortcut is held.

A flaw in any of those is more serious than a normal UI bug. Reports touching
shortcut capture, key injection, or the saved permission are treated as high
severity by default.

## What stays on your machine

Audio is captured to memory, transcribed on-device, and discarded — it is never
written to disk and never uploaded. Transcripts are not stored; the recognised text is
written to the log only when debug logging is turned on.

The app makes exactly one kind of outbound request: downloading the language pack
(from Hugging Face, checked against a fixed SHA-256 before use). Nothing else leaves the machine.

## Scope

In scope:

- Vanuku Dictate (`apps/lite`), including its Linux portal code and its Windows backend
- the saved keyboard-permission token and the single-instance lock
- model download and verification

Out of scope:

- vulnerabilities in third-party dependencies with no exploitable path in
  Vanuku Dictate — report those upstream
- attacks requiring an already-compromised machine or physical access to an
  unlocked session
- the marketing site's static content

## Supported versions

Vanuku Dictate is pre-1.0. Only the latest release receives security fixes.
