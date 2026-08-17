# Security policy

## Reporting a vulnerability

**Please do not open a public issue for security problems.**

Report privately through [GitHub Security Advisories][advisories] on this
repository, which lets us discuss and fix the issue before it becomes public.

Please include:

- what an attacker can do, and what access they need to start
- the steps to reproduce it
- the affected version (Settings → About → **Copy diagnostics** collects the
  version, platform and insertion backend for you)

We aim to acknowledge a report within 7 days and to ship a fix or a mitigation
plan within 30.

<!-- TODO(gyanendra): replace <owner>/<repo> with the real repository path. -->
[advisories]: https://github.com/<owner>/<repo>/security/advisories/new

## Why this project is security-sensitive

Swaraq needs more privilege than a typical desktop app, and it is worth being
explicit about what that means:

- **It reads the keyboard globally.** Hold-to-talk works in any window, so the
  app watches for the hold key system-wide. On Linux this reads evdev devices.
- **It types into other applications.** Dictated text is injected into whatever
  window has focus, through `uinput` on Linux.
- **It records the microphone** while the hold key is down.

A flaw in any of those is more serious than a normal UI bug. Reports touching
input capture, input injection, or the one-time privilege grant are treated as
high severity by default.

## What stays on your machine

Audio is captured to memory, transcribed on-device, and discarded — it is never
written to disk and never uploaded. Transcripts are stored only when history is
switched on, and only locally.

The app makes exactly one kind of outbound request: downloading a speech model
you selected. Nothing else leaves the machine.

## Scope

In scope:

- the desktop application and its Rust backend
- the one-time input-access grant and the script it runs
- model download and verification

Out of scope:

- vulnerabilities in third-party dependencies with no exploitable path in
  Swaraq — report those upstream
- attacks requiring an already-compromised machine or physical access to an
  unlocked session
- the marketing site's static content

## Supported versions

Swaraq is pre-1.0. Only the latest release receives security fixes.
