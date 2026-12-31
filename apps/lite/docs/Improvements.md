# Possible improvements — Vanuku Dictate

> **Status: ideas only. Nothing in this document is planned, approved or implemented.**
> It is a backlog of things that could make Vanuku Dictate better, kept so they are not forgotten and not
> re-invented. Read [README.md](../README.md) for the goals and [Architecture.md](Architecture.md) for
> the design these ideas build on.

## How to read this document

Each idea has an ID (`I-01`, …) so it can be referred to from issues, the decision log and commits.

**Every idea is "not adopted" until the project owner says otherwise.** An idea moves forward like
this:

1. The owner decides to adopt it.
2. The decision is written in the [decision log](Architecture.md#decision-log), with the reason.
3. It is attached to a milestone in [Architecture.md](Architecture.md#milestones-and-acceptance), with
   acceptance criteria.
4. Only then is code written.

Some ideas touch a stated non-goal or a privacy decision. Those carry **⚠ Decision needed**: do not
start them, and do not treat the idea's presence here as permission.

| Label      | Meaning                                                              |
| ---------- | -------------------------------------------------------------------- |
| **Effort** | S: days or less. M: a week or two. L: longer, or needs a spike first |
| **Needs**  | What must be true or measured first                                  |
| **Facts**  | What is actually known, as opposed to hoped                          |

Nothing here has been measured on a running Vanuku Dictate, because it does not exist yet. Where an idea
rests on a TinyASR capability, that capability was seen in upstream's source; how well it works in
practice is **not** verified.

## Contents

1. [Recognition quality](#1-recognition-quality)
2. [Everyday usability](#2-everyday-usability)
3. [Performance and footprint](#3-performance-and-footprint)
4. [Security and robustness](#4-security-and-robustness)
5. [Reach and distribution](#5-reach-and-distribution)
6. [Already tracked elsewhere](#6-already-tracked-elsewhere)
7. [Ideas we would not do](#7-ideas-we-would-not-do)
8. [Triage: start, soon, later, not needed](#8-triage-start-soon-later-not-needed)

## 1. Recognition quality

### I-01 — Custom vocabulary (hotwords)

- **What:** a `vocabulary = [...]` list in the config that biases recognition toward names, jargon and
  product terms.
- **Why:** dictation fails most visibly on proper nouns and domain words. This is the most useful
  user-facing feature not yet in the plan.
- **Facts:** TinyASR's `Session` and `Transcription` both expose context biasing
  (`set_context_phrases` for explicit phrases, `set_context` for text sources, with a score and a
  default score). It applies to the full-context pass.
- **Needs:** an evaluation (I-03) to confirm biasing helps without hurting normal words; a sensible
  default score; a limit on list size if long lists slow decoding.
- **Effort:** S.

### I-02 — Replacements file

- **What:** a deterministic find-and-replace pass after recognition, for example fixing a name that is
  always misrecognised, or writing an English loanword in the script the user prefers.
- **Why:** in the desktop integration's test, the Hindi pack wrote some English words in Latin script
  (for example "wheelchair"). A replacements file fixes known cases immediately and predictably,
  without touching the model.
- **Facts:** none needed from TinyASR; this is plain text processing after the engine.
- **Needs:** a rule format that is simple to explain (whole word, case handling) and tested on
  Devanagari and Arabic-script text, where word boundaries differ from Latin.
- **Effort:** S.

### I-03 — Evaluation harness

- **What:** a command that runs each language pack over public test audio (FLEURS, Common Voice) and
  reports word and character error rates, so packs, versions and settings can be compared.
- **Why:** today there are two Hindi clips and no numbers. Decisions about hotwords, beam width,
  decoding mode and code-mixing all need measurements.
- **Facts:** upstream publishes its own FLEURS and Common Voice results per language. Those are
  upstream's figures, on upstream's setup.
- **Needs:** a way to fetch test audio without committing it to the repository; licence checks on the
  test sets.
- **Effort:** M. **Do this early:** several other ideas depend on it.

### I-04 — Hindi–English code-mixing

- **What:** measure and improve how mixed-language speech is written.
- **Why:** real dictation mixes languages. The Hindi pack wrote some English words in Latin script,
  which may be what some users want and what others do not.
- **Options to evaluate:** the replacements file (I-02), a per-language hotkey (I-05), or choosing an
  English pack for a given dictation.
- **Needs:** I-03, and real mixed-speech samples.
- **Effort:** M, mostly evaluation.

### I-05 — Language selection without auto-detect

- **What:** one hotkey per language, or a quick tray switch, so changing language costs one gesture.
- **Why:** a session recognizes exactly one language, chosen before the first word. Making the choice
  fast is the simple answer to that limit.
- **Related:** automatic detection with TinyASR's separate `tinylid` model is tracked in
  [section 6](#6-already-tracked-elsewhere).
- **Effort:** S.

### I-06 — Sentence-quality settings

- **What:** expose beam width (TinyASR defaults to 4) as a setting, and decide whether punctuation and
  capitalisation should be switchable.
- **Why:** beam width trades accuracy for speed; some users will want faster, some more accurate.
- **Needs:** I-03 to show whether the setting matters in practice.
- **Effort:** S.

## 2. Everyday usability

### I-10 — Lock mode (hands-free)

- **What:** hold to talk as usual; double-tap the key to keep listening until pressed again.
- **Why:** helps with long dictation and anyone who cannot hold a key comfortably. Toggle mode is
  already planned, but lock mode keeps the hold gesture as the default.
- **Needs:** a rule for telling a double-tap from two separate holds, and a visible "still
  listening" indicator, because an open microphone must never be ambiguous.
- **Effort:** S–M.

### I-11 — Cancel, and undo

- **Cancel is now in the design, not an idea.** [Architecture.md](Architecture.md#hotkey-capture) has a
  short-tap discard, an optional `cancel_key` that defaults to none, and a tray item. `Esc` was
  rejected: a global listener cannot swallow a key, so `Esc` would also reach the focused application.
- **Undo is not recommended.** The idea was a hotkey that removes the text last inserted. That needs a
  reliable way to delete text in someone else's application. With typed text it means sending the
  right number of backspaces; with pasted text it depends on that application's own undo. Where it
  cannot be done correctly it should be absent, not unreliable. See [section 7](#7-ideas-we-would-not-do).
- **Effort:** none for cancel; undo is not planned.

### I-12 — Spoken punctuation and line commands

- **⚠ Decision needed.** The README lists "command mode" as a non-goal.
- **What:** words such as "new line" or "full stop" produce the character instead of the words. If
  anything is adopted, the narrow version is a line-break command only.
- **Why:** the model already writes punctuation by itself, so this only matters for explicit control
  such as paragraph breaks.
- **Needs:** a decision on whether this is a command mode (non-goal) or a small text rule. A narrow
  version, limited to line breaks, may sit comfortably inside the current scope.
- **Effort:** S for the narrow version.

### I-13 — More settings from the tray

- **What:** change hotkey, microphone and decoding mode from the tray menu, and add launch at login.
- **Already in the design:** picking the **language** from the tray. It is stored in a separate
  `state.toml`, so the app never rewrites a `config.toml` the user may have edited and commented.
  Anything added here should use the same file.
- **Why:** editing a TOML file is a high bar for non-technical users, but a settings window would
  break the project's size goal. The tray menu is the middle path.
- **Needs:** launch at login is separate work on each platform (a desktop autostart entry, a registry
  key or login item, a launch agent); a decision on which settings really belong in the menu.
- **Effort:** M.

### I-14 — Per-application profiles

- **What:** a different language or insertion method depending on the focused application, for
  example a terminal versus a browser.
- **Why:** terminals want a different paste shortcut, and people often work in different languages in
  different applications.
- **Needs:** a way to identify the focused application, which differs sharply between X11, Wayland
  and the other platforms, and on Wayland may not be possible at all for a plain client.
- **Effort:** L, because of that platform variation.

### I-15 — Guided setup for the input-device grant

- **What:** on first run, test the microphone and the one-time Linux input-device grant, and say
  exactly what is missing and how to fix it.
- **Already in the design:** the **first-run model download** (consent, progress, retry) is in
  [Model management](Architecture.md#first-run) and milestone M2. What remains here is the
  permission side.
- **Why:** on Linux, most failures are a missing grant. `doctor` is already planned; this makes it run
  automatically and read clearly.
- **Facts:** the desktop app already detects and can perform the Linux grant; that logic can be
  adapted.
- **Effort:** S–M.

### I-16 — Opt-in transcript history

- **What:** a local, off-by-default log of recent dictations.
- **Why:** recovering text after a failed insertion, or after closing the wrong window.
- **Needs:** ⚠ **Decision needed.** The design stores no transcripts by default. An opt-in must say
  where text is kept, for how long, and how to delete it.
- **Effort:** M.

## 3. Performance and footprint

### I-20 — Preload at login

- **What:** load the model in the background after login so the first dictation is not slow.
  (Unloading after an idle period is already in
  [Model management](Architecture.md#loading-and-unloading), and audio is buffered while the model
  loads, so a cold start no longer loses the first words.)
- **Why:** model load time is unmeasured and may be noticeable on the first dictation.
- **Needs:** the load time from the M0 `bench`. If loading is fast, this adds nothing.
- **Effort:** S.

### I-21 — Low-power mode on battery

- **What:** use TinyASR's `low_cpu` session option and fewer threads when on battery.
- **Facts:** `Options::low_cpu` exists. It runs the end-of-turn head once per pause on a shorter window
  and spaces out re-decodes. Its effect on accuracy is unmeasured here.
- **Needs:** a portable way to detect battery state, and I-03 to check accuracy is not hurt.
- **Effort:** S.

### I-22 — Pre-roll buffer

- **What:** keep a fraction of a second of audio from before the key press, so the first syllable is
  never clipped.
- **Why:** opening the microphone on key press has a start-up delay. Whether that clips speech is
  unmeasured (risk 10 in the Architecture).
- **Part of the problem is already solved.** The design now opens the microphone the instant the key
  goes down and buffers audio while the model loads. What remains is only the device's own start-up
  time, which M1 measures.
- **Needs:** ⚠ **Decision needed.** A pre-roll requires the microphone to be open while the key is
  **not** held. That contradicts the decision to open it only while held, which exists for privacy
  and so that the operating system's microphone indicator is truthful. Only reconsider it if
  measurement shows real clipping, and then only with a clearly visible state.
- **Effort:** M.

### I-23 — Performance budget enforced in CI

- **What:** turn the size, memory and speed targets in the Architecture into measured numbers, and
  fail the build if they are exceeded.
- **Why:** "lightweight" erodes one dependency at a time unless something notices.
- **Needs:** the M0 `bench` command and a stable CI runner for timing.
- **Effort:** M.

### I-24 — Pin threads and cores

- **What:** tune where TinyASR's worker threads run, for example away from the audio thread's core.
- **Facts:** TinyASR's extra threads inherit the calling thread's CPU affinity on Linux and Android,
  so affinity can be set from our side.
- **Needs:** evidence of a problem first. This is an optimisation to try only if audio glitches
  appear under load.
- **Effort:** S.

## 4. Security and robustness

### I-30 — Fuzz the model loader

- **What:** feed corrupted and malformed model files to TinyASR's loader and fix crashes.
- **Why:** it parses a binary format. The download is protected by a checksum, but a file placed by
  hand, or the config pointing at one, is not.
- **Facts:** the loader is TinyASR's code, so fixes may need to go upstream or into our vendored copy.
- **Effort:** M.

### I-31 — A daemon with no network access

- **What:** after the one-time download, run the long-lived daemon in a state where it cannot open
  network connections at all.
- **Why:** it turns "audio never leaves your machine" from a promise into something the operating
  system enforces.
- **Needs:** ⚠ **Decision needed.** Two designs, each with a cost:
  - a separate downloader process or subcommand, which sits awkwardly with the "single binary"
    decision unless it is the same binary run with a different argument;
  - the daemon restricting itself after startup (on Linux, a kernel sandbox such as Landlock or
    seccomp), which is Linux-specific and needs equivalents on Windows and macOS.
- **Effort:** L.

### I-32 — Never lose a transcript

- **What:** if recognition or insertion fails part-way, put what exists on the clipboard and say so.
- **Facts:** the design already says the transcript is never lost when insertion fails. This extends
  the rule to a recognition failure mid-dictation.
- **Effort:** S.

### I-33 — Signed releases and reproducible builds

- **What:** sign the published binaries and make builds reproducible, so users can verify what they
  run.
- **Why:** this app can read the keyboard and inject keystrokes, so the trust bar for its binary is
  high.
- **Effort:** M–L, depending on how much of each platform's signing is done.

### I-34 — Dependency and licence audit in CI

- **What:** a check that fails if a dependency's licence is not on an agreed list, or if `tinyasr` is
  ever resolved from crates.io or a git source.
- **Why:** the TinyASR licence history (GPL until 2026-12-29) is exactly the kind of mistake an
  automatic check prevents.
- **Effort:** S.

## 5. Reach and distribution

### I-40 — Packages

- **What:** `.deb`, `.rpm` and AppImage for Linux, and installers for Windows and macOS.
- **Update (2026-12-31): built for Linux.** `packaging/linux/` now makes a tarball with an installer,
  a `.deb`, an `.rpm`, an AppImage and a Flatpak, and `.github/workflows/release.yml` builds them on a
  tag. Built and installed in containers only; the workflow has never run on GitHub. Still open:
  Windows installer, macOS notarization, code signing (I-33), a Flathub submission, and arm64.
- **Update (2026-12-30):** a Flatpak is now a good fit, not a poor one. The earlier objection was
  `/dev/uinput` and raw key capture; Linux uses the desktop portals instead, which are what a Flatpak
  sandbox is designed to use. Whether the hotkey and input portals behave inside the sandbox is not
  tested. See [Sharing options](../README.md#sharing-vanuku-dictate) in the README for the full comparison.
- **Effort:** M.

### I-41 — More CPU architectures

- **What:** ARM Linux, Windows on ARM, and Intel Macs.
- **Facts:** TinyASR has SIMD kernels for ARM and x86_64, and upstream benchmarks Apple Silicon. We
  have not built or run on any of them.
- **Needs:** CI runners or hardware for each, and a check that our own dependencies build.
- **Effort:** M per target.

### I-42 — Roman-script (transliterated) output

- **What:** an opt-in setting that writes Hindi, Marathi or Urdu in Latin letters.
- **Why:** it would also sidestep the Linux problem of typing non-Latin text.
- **⚠ Decision needed:** it changes the language of the output, and romanising Indic scripts has no
  single standard, so results would vary and many users would find them unnatural. Treat this as
  speculative.
- **Effort:** M–L, mostly to find a transliteration scheme people actually want.

### I-43 — More language packs, and choosing one

- **What:** support the other TinyASR packs beyond `hi-mr-ur`, starting with the English ones, and a
  `--pack` option on `setup` and `run` to pick one.
- **Update (2026-12-31): built.** All 38 upstream packs are in the catalog, and `--pack` works on
  `setup`, `run`, `start`, `doctor`, `insert-test`, `transcribe`, `bench` and `record` (command line,
  then `config.toml`, then the default). `vanuku-dictate models` lists them. Not built: switching packs
  while the daemon runs. Recognition was checked only for the four English packs plus Spanish,
  Italian and Persian, with synthesized speech; quality in the rest is unjudged (I-03).
- **Earlier (2026-12-30):** `--pack` was deferred. Today `pack` is set only in `config.toml`, and the catalog has one pack.
- **English:** upstream has `en-es-it-pt`, `en-ru-uk`, `en-fa` and `en-km` (30–33 MB each). Only one
  pack is loaded at a time, so a Hindi user who also needs English would have to switch packs, which
  reloads the model (about 0.4 s). Mixed Hindi and English speech within one sentence is not solved by
  a second pack (risk 4).
- **Facts:** upstream publishes 38 packs covering 75 languages. Each needs its own verified
  checksum before it appears in the catalog.
- **Effort:** S per pack, plus I-03 to check quality.

### I-44 — Localised interface text

- **What:** translate tray menu items and notifications.
- **Why:** the app is aimed at speakers of languages other than English.
- **Effort:** S–M.

## 6. Already tracked elsewhere

These are not new. They are listed so this document is complete, and each already has a place in the
Architecture.

| Idea                                        | Where it is tracked                                                                                     |
| ------------------------------------------- | ------------------------------------------------------------------------------------------------------- |
| Live (streaming) decoding                   | [Decoding modes](Architecture.md#decoding-modes), milestone M3                                          |
| Partial-text overlay                        | [Components](Architecture.md#components) and risk 7, milestone M3                                       |
| Automatic language detection with `tinylid` | Risk 6 in [Risks](Architecture.md#risks-and-open-questions)                                             |
| Toggle mode                                 | [Hotkey capture](Architecture.md#hotkey-capture)                                                        |
| `doctor` command                            | [Source layout](Architecture.md#source-layout)                                                          |
| Unloading the model when idle               | [Model management](Architecture.md#model-management)                                                    |
| Cancelling a dictation                      | [Hotkey capture](Architecture.md#hotkey-capture): short-tap discard, optional cancel key                |
| First-run model download from the tray      | [Model management](Architecture.md#first-run), milestone M2                                             |
| Decoding while recording (on-release)       | [Decoding modes](Architecture.md#decoding-modes), to be confirmed in M0                                 |
| Choosing the language from the tray         | [Components](Architecture.md#tray) and the state file in [Configuration](Architecture.md#configuration) |
| Never losing a failed transcript            | [Clipboard hygiene](Architecture.md#clipboard-hygiene-applies-to-every-paste-path), in memory only      |
| Fewer dependencies via system `curl`        | [Size options](Architecture.md#size-options-considered-and-not-adopted), **do not implement**           |
| Embedding the model in the binary           | [Size options](Architecture.md#size-options-considered-and-not-adopted), **do not implement**           |

## 7. Ideas we would not do

Considered and not recommended, with the reason, so they are not proposed again without new facts.

| Idea                                         | Why not                                                                                       |
| -------------------------------------------- | --------------------------------------------------------------------------------------------- |
| ~~Ship as a Flatpak~~ (reopened, see I-40)   | The old reason (`/dev/uinput`, raw key capture) no longer applies now that Linux uses portals |
| Cloud or server transcription                | Defeats the privacy goal, and is a non-goal                                                   |
| A settings window or webview                 | The size goal; the tray menu (I-13) is the compromise                                         |
| Bundling several engines                     | The project is TinyASR only by design                                                         |
| Telemetry or crash reporting that sends data | Contradicts "no network after install"                                                        |
| Auto-update that downloads binaries          | Needs a signed release endpoint first (I-33), and widens the network surface                  |
| Undo the last dictation (part of I-11)       | Deleting text in another application cannot be made reliable everywhere                       |

## 8. Triage: start, soon, later, not needed

This is a recommendation for the owner, not a decision. Anything adopted still goes through the
steps at the top of this document. **Anything marked ⚠ waits for the owner regardless of this list.**

### Start: build into the first milestones (M0–M2)

These either prevent a mistake that is expensive to undo, or the app is not usable without them.

| Idea                              | Why now                                                                                                                                                    |
| --------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **I-23** performance budget       | The M0 `bench` command turns every size and speed guess into a number; CI then guards it                                                                   |
| **I-03**, minimal form            | A regression test on the two reference clips, plus a word-error-rate script. Not the full harness yet                                                      |
| **I-34** licence and source audit | `tinyasr` was GPL until 2026-12-29. A check that it never resolves from crates.io or git costs little and prevents the one mistake that is awkward to undo |
| **I-32** never lose a transcript  | Half is already in the design; extend it to a recognition failure mid-dictation                                                                            |
| **I-15**, permission side         | The model download is already in M2. A readable explanation of the missing input-device grant is what stops most Linux failures                            |

### Soon after M2, once there are measurements

| Idea                                                 | Why then                                                                                                             |
| ---------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| **I-01** hotwords, **I-02** replacements             | Small, and the clearest fix for English words appearing in Latin script. Both are better judged against I-03 numbers |
| **I-04** code-mixing, **I-05** a hotkey per language | Need real mixed-speech samples, and I-05 is the simple answer to the one-language-per-session limit                  |

### Later

| Idea                                                                                                    | Note                                                                 |
| ------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------- |
| I-10 lock mode                                                                                          | Toggle mode already covers hands-free use                            |
| I-13 more tray settings                                                                                 | Including launch at login                                            |
| I-20 preload at login, I-21 low-power mode                                                              | Only if M0 shows load time or battery use matters                    |
| I-30 fuzz the model loader, I-33 signed releases                                                        | Before wider distribution                                            |
| I-40 packages (Linux built), I-41 more CPU architectures, I-43 more language packs and `--pack` (built) | Linux packages and `--pack` exist; the rest waits for real-world use |
| I-31 network-free daemon                                                                                | ⚠ Needs a design decision first                                     |

### Not needed, or not now

| Idea                          | Why                                                                                                              |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------- |
| I-06 beam-width setting       | The default is sensible; add it only if I-03 shows it matters                                                    |
| I-11 undo                     | Cannot be done reliably in other applications (cancel is already in the design)                                  |
| I-12 spoken punctuation       | ⚠ Conflicts with the "no command mode" non-goal. At most, a line-break command                                  |
| I-14 per-application profiles | A Wayland client cannot learn which application has focus                                                        |
| I-16 transcript history       | ⚠ Conflicts with the no-storage default; the in-memory last dictation covers recovery                           |
| I-22 pre-roll                 | ⚠ Conflicts with the open-only-while-held privacy decision; buffering during model load solved the real problem |
| I-24 thread pinning           | An optimisation with no evidence of a problem                                                                    |
| I-42 roman-script output      | ⚠ Speculative: romanising Indic scripts has no standard                                                         |
| I-44 localised interface      | Premature for a tray menu of a handful of items                                                                  |
