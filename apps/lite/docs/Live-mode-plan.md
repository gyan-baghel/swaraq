# Plan: live partial-text mode (M3)

**Status (2026-12-31): phases 0–5 are built behind `decoding = "live"`, which is off by default. Insertion while the key is held does not work; see [What went wrong with per-sentence insertion](#what-went-wrong-with-per-sentence-insertion).
They compile and are unit-tested, and phase 0 was measured with the real model. Nothing has been
tried on a desktop: see [Progress and results](#progress-and-results).** It was written after reading the code that would
change (`daemon.rs`, `platform.rs`, `asr/engine.rs`, `audio/capture.rs`, `audio/resample.rs`,
`linux/typist.rs`, the three `Ui` implementations) and the vendored `tinyasr` `Session`. Where a claim
rests on reading code instead of running it, the plan says so. Background and the original design are in
[Architecture.md](Architecture.md#decoding-modes) and the milestone is
[M3](Architecture.md#m3--live-mode).

## Progress and results

| Phase | State                                                                                                                                                       |
| ----- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 0     | **Done and measured.** `vanuku-dictate transcribe FILE --live [--realtime] [--low-cpu]`                                                                     |
| 1     | **Done.** `resample::Stream`, tested against `to_16k` for 44.1 and 48 kHz and odd block sizes                                                               |
| 2     | **Done.** `Capture::drain()`; audio taken still counts against `max_seconds`                                                                                |
| 3     | **Done.** `src/live.rs` (rules, tested with scripted fakes) and the daemon wiring; `decoding` and `partial_text`                                            |
| 4     | **Done.** `InsertStream`: Linux saves the clipboard once and restores it once; Windows and macOS type each piece                                            |
| 5     | **Done for the tray tooltip only.** No notification route, no overlay. Whether GNOME draws the tooltip is untested                                          |
| 5b    | **Done (Linux tray only):** a menu choice, "Insert when I let go" or "Insert while I speak", saved in `state.toml`. Windows and macOS have no such menu yet |
| 6     | Docs: this section, the README, Architecture and the changelog                                                                                              |

**What phase 0 measured** (2026-12-31; the owner's 7.7 s Hindi and English clip, plus that clip joined three
times with 1.5 s of silence between, 26.2 s; release build, up to 4 threads, audio delivered at real
speed):

- With the default settings the live text was **identical to decoding the whole recording at once**, on both clips.
- A sentence was committed about **0.3–0.5 s after its speech ended**, also across a 1.5 s pause. A dictation
  with no pause commits only when the key is released, as before.
- Each 100 ms push took 0.1–0.6 s of decoding. Over the 7.7 s clip that was 3.1 s of work, and over the
  26.2 s clip 9.7 s. That is **about 0.35–0.4 s of decoding per second of speech, against about 0.05 for
  on-release decoding**: roughly seven times the CPU while speaking. A push that took longer than 100 ms
  delays the next one, but the total stayed under real time, so it caught up.
- Peak memory 85–95 MiB.
- **`--low-cpu` made the text worse**: it committed "Kiyane" for the speaker's name, and a committed
  sentence cannot be corrected. So live mode uses the default settings.
- Provisional text is unstable: "Kenna", "ज्ञानेंद्र", "full-stagram", "full stack developer" came out in turn.
  It is fine to look at, and not to type.
- Fed faster than real time, the same clip took 6.9 s of decoding. The session's own pacing depends on a
  wall clock, so measure with `--realtime`.

This is one speaker, one machine and two clips made from one recording. It says live mode can match
on-release text, not that it always will.

## What went wrong with per-sentence insertion

The first desktop test (2026-12-31) found that long dictations in live mode stopped partway. The cause,
from reading the code and the symptom, not yet proven by an experiment: a sentence was pasted while the
user still held the shortcut (Ctrl+Alt+Space). The paste sends Ctrl down, V, Ctrl up through the portal.
The compositor then sees Ctrl released, which ends the shortcut hold, so the daemon stops recording in the
middle of speech. Pasting with Ctrl+Alt still down would also have been Ctrl+Alt+V, not a paste.

So with a trigger that contains modifiers, **nothing can be typed while the key is held**. The daemon now
recognises while you speak but holds every sentence and inserts them together 0.35 s after the release
(the same wait that keeps Ctrl and Alt from still being down). What live mode still buys: with a long
dictation only the last sentence is left to recognise at the release, instead of the whole recording
(about 4 s for a 55 s dictation on-release, against about 0.2 s). What it no longer does: show text in the
app while you speak. A trigger without modifiers (for example a bare F-key) would allow it; that is
untested and not built.

A separate failure was seen in the log: `AccessDenied: Invalid session` when setting the clipboard, after
`xdg-desktop-portal-gnome` reported the Mutter remote-desktop session gone. The cause is not known. The
daemon does not recover from it; restart it.

## 1. What we are building

Today you hold a key, speak, release, and the whole text is recognised and pasted once. Live mode adds:

1. **Partial text:** words appear somewhere visible while you are still speaking.
2. **Per-sentence insertion (optional):** each finished sentence is pasted as soon as the model says it
   is final, instead of everything at release.

These are separable. Partial display is low risk. Per-sentence insertion is where the risk is, because
text already typed cannot be taken back. The plan builds them in that order and lets us stop after the
first.

**What live mode will not do.** Latency after release is already about 0.3–0.4 s for a 5–7 s dictation
(measured at M2), and a sentence is final only after a pause, so a run-on dictation with no pause still
inserts everything at release. The real gains are feedback while speaking and earlier insertion of long
dictations with pauses. If the owner wants faster text after release, this is the wrong feature.

## 2. What the code does today (read, not assumed)

| Part              | Today                                                                                                              | Consequence for live mode                                                                               |
| ----------------- | ------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------- |
| Capture           | `Capture` appends to one `Mutex<Vec<f32>>` until `stop()` returns it all                                           | Needs a way to take new audio while recording                                                           |
| Resampling        | `resample::to_16k` converts a whole recording in one call (its own comment says live mode needs a chunked variant) | Needs a streaming resampler                                                                             |
| Main loop         | `recv_timeout` on events and the hold deadline; on `Stop` it sends one `Job::Dictate{samples}`                     | Needs a periodic tick while recording, and start / chunk / finish messages instead of one job           |
| Worker            | One thread owns `Engine`; runs `engine.transcribe(samples)` then one `inserter.paste`                              | Must decode chunks as they arrive, and a language change cannot happen mid-session (see 4.3)            |
| Recognition       | `Transcription` (one pass, whole audio) from `tinyasr`                                                             | Live mode uses `tinyasr::Session`, a different code path with its own accuracy                          |
| Insertion         | `Inserter::paste(text, …, restore)`: save clipboard, set, Ctrl+V, wait until served, restore                       | Restoring after _every_ part would fight itself; the old clipboard must be saved once and restored once |
| `Ui`              | `notify`, `set_status`, `set_language`                                                                             | Needs a way to show partial text                                                                        |
| Cancel            | An epoch counter checked before decode and before insert                                                           | Still works, but text already pasted stays                                                              |
| Windows, macOS ui | `set_status` and the tray are separate implementations                                                             | Each needs the new method (a no-op is acceptable at first)                                              |

## 3. Facts about `tinyasr::Session` that shape the plan

Read from `vendor/tinyasr/src/session.rs` and `lib.rs`; **none of it has been run by us yet.**

- `Session::new(&Models, lang, Options)` **borrows** `Models`. Our `Engine` owns `Models`, so a session
  lives only as long as a borrow of the engine inside the worker thread.
- `push(&[f32])` takes 16 kHz audio of any length and returns events; `finish()` flushes. Decoding runs
  _inside_ these calls, so a slow re-decode blocks the worker.
- Events: `Commit(words)` final and never changes; `Partial{open, tail}` replaces the previous partial
  (display only); `Replace` replaces all committed words but is emitted **only if the `tinypar`
  formatter is loaded, which we never do** (`Engine::load` never calls `set_para`), so we can ignore it;
  `Eou` is diagnostic.
- A sentence is committed when the end-of-turn head decides the speaker finished (about 0.24 s of
  silence), after 3 s of silence anyway, or on sentence punctuation. The last sentence is committed
  only at `finish()`.
- Re-decodes are rate-limited by `Options::decode_rtf` (default 0.1) and `low_cpu`. CPU use while
  speaking will be higher than today, when we do nothing until release.
- The language is fixed for a session.

## 4. Design decisions (with the choice made, and what would change it)

### 4.1 Keep both modes; default stays on-release

`config.toml` gets `decoding = "on-release" | "live"` (default `on-release`), the names already reserved
in the Architecture. On-release code is not modified beyond what the new seams need, so a bug in live
mode cannot affect the tested path, and removing live mode later is deleting files.

### 4.2 Audio reaches the worker in chunks

The main loop wakes every ~100 ms while recording, takes the new samples from the `Capture` buffer
(a new `Capture::drain()`), and sends them to the worker. The audio callback stays "copy and return":
no allocation, no channel send. The `max_seconds` cap becomes a cap on total samples, not buffer size.

Alternative rejected: sending from the audio callback. It would put an allocation and a channel send on
the real-time thread.

### 4.3 One live dictation is one job on the worker

`Job::Live` carries a channel of `Chunk(Vec<f32>)` / `Finish` / (cancel is the epoch). The worker creates
the `Session`, loops on the chunk channel, then finishes. Because the session borrows the engine, a
`Job::Language` that arrives meanwhile waits in the job queue and applies afterwards. **Behaviour
change to document:** pressing the language key during a live dictation takes effect on the next one.

### 4.4 A streaming resampler

A new `resample::Stream` (rubato `Fft`, same fixed-ratio settings as `to_16k`) that accepts input blocks,
carries the remainder between calls, and drops the filter delay once. Acceptance: feeding a signal in odd
block sizes gives the same samples as `to_16k` on the whole signal, within the filter delay. The device
rate is usually 48 kHz or 44.1 kHz; 16 kHz devices skip it.

### 4.5 Insertion becomes a stream

Add to `Inserter` a way to insert several parts as one operation:

```text
fn begin(&self, key: PasteKey, restore: bool) -> Result<Box<dyn InsertStream>>
trait InsertStream { fn push(&mut self, text: &str) -> Result<()>; fn finish(self: Box<Self>); }
```

- **Linux:** `begin` reads the clipboard text once; each `push` does set-text, delay, paste key, wait
  until served; `finish` restores once. This reuses `Typist` internals, so the verified clipboard logic
  is not rewritten.
- **Windows and macOS:** each `push` types the text with the existing Unicode typing; `finish` does
  nothing (no clipboard is touched).
- `paste()` stays as it is for on-release mode.

Joining parts: a later commit needs a leading space, except where `Word::join` says the word joins the
previous one (Khmer, Chinese). The existing `write` and `append` helpers in `engine.rs` already encode
this and become the shared rule.

### 4.6 What cancel means in live mode

Cancel stops feeding, drops the session and inserts nothing more. **Text already pasted stays**; we do
not synthesise undo. This is written into the user documentation, and the acceptance test is "cancel
mid-sentence inserts nothing further", as in the Architecture.

### 4.7 Showing partial text

**This is the open design question, and the first prototype answers it.** Add
`Ui::set_partial(&self, text: &str)` with a default that does nothing. What each platform can do:

| Option                         | Where                                            | Verdict (before testing)                                                                                                                                       |
| ------------------------------ | ------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Tray tooltip or menu line      | Linux, Windows, macOS                            | Cheap, but GNOME's AppIndicator extension may not show tooltips, and a closed menu shows nothing                                                               |
| Replacing desktop notification | Linux, macOS (via `osascript` it cannot replace) | Possible on Linux with `replaces_id`. **Privacy risk:** GNOME keeps notification history, which would hold dictated text. Needs a test of the `transient` hint |
| Always-on-top overlay window   | Windows, macOS                                   | Feasible (a non-activating topmost window) but adds a UI surface and code that nobody here can run                                                             |
| Always-on-top overlay window   | GNOME Wayland                                    | **Not available** to a plain client (Architecture risk 7); layer-shell works on KDE and wlroots only                                                           |

Default plan: build partial display for the tray tooltip and a notification on Linux behind `overlay`,
check GNOME's behaviour and the history question with the owner at the screen, and keep Windows and macOS
overlays out of scope until someone can run them.

### 4.8 No new dependencies expected

`tinyasr` (vendored) and `rubato` are already present. A Windows or macOS overlay might need more
`windows-sys` features or `objc2-app-kit` classes already pulled in; that is decided later, not now.

## 5. Phases

Each phase ends with fmt, clippy `-D warnings` (Linux and Windows target), and `cargo test --lib`, and
leaves the on-release path working. No phase is committed without being asked.

| Phase | Work                                                                                                                                                    | Files                                                                                    | Exit criterion                                                                                                                                         |
| ----- | ------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| **0** | **Measure first.** `transcribe --live FILE`: feed a WAV to a `Session` in real-time-sized chunks and print each event with the audio time and wall time | `asr/engine.rs` (a `Live` wrapper), `cli.rs`                                             | Real numbers on: when sentences commit, how stable partials are, CPU and memory, and whether the final text equals on-release output on our clips      |
| **1** | Streaming resampler                                                                                                                                     | `audio/resample.rs`                                                                      | Odd-block-size equivalence tests pass                                                                                                                  |
| **2** | `Capture::drain()`, total-sample cap                                                                                                                    | `audio/capture.rs`                                                                       | Unit tests on the shared buffer logic; `record` unchanged                                                                                              |
| **3** | Live worker with a fake recognizer trait, and the daemon wiring behind `decoding = "live"`                                                              | `daemon.rs` (or a new `live.rs`), `config.rs`, `asr/engine.rs`                           | Tests: sentences inserted in order, none twice, none lost across pauses, cancel inserts nothing further, short tap discarded, language change deferred |
| **4** | `InsertStream` and the three platform implementations                                                                                                   | `platform.rs`, `linux/typist.rs`, `linux/mod.rs`, `windows/insert.rs`, `macos/insert.rs` | Linux: clipboard saved once and restored once, tested with fakes where possible; owner test on GNOME                                                   |
| **5** | `Ui::set_partial` and the Linux display chosen in 4.7                                                                                                   | `platform.rs`, `linux/tray.rs` or `linux/notify.rs`, `windows/tray.rs`, `macos/mod.rs`   | Owner sees partial text on GNOME, and the notification history question is answered                                                                    |
| **6** | `doctor`, README, Architecture, Improvements, CHANGELOG, decision log                                                                                   | docs, `cli.rs`                                                                           | Docs say what ran and what did not                                                                                                                     |

**Gate after phase 0.** If the live text is noticeably worse than on-release, or sentences commit too
late to matter, stop and report instead of continuing. Phases 1–2 are harmless to keep either way.

**Gate after phase 3, before phase 4.** Ship partial display only (phase 5) with insertion still on
release if the owner prefers; per-sentence insertion is the part with irreversible effects.

## 6. Testing

- **Unit tests (no model, no desktop):** the streaming resampler; the live worker against a fake
  recognizer that scripts `Commit` and `Partial` events (ordering, spacing, `join`, cancel at each
  point, empty commits, the sample cap); the insert-stream sequencing with a fake inserter.
- **With the real model, headless:** phase 0's `transcribe --live` on the existing Hindi clips and on
  synthesized English clips for the English packs; compare to `transcribe` output.
- **Needs the owner at the screen (never run without asking):** per-sentence paste into a text editor,
  a browser field, an Electron app and a terminal; a 60 s dictation with pauses; cancel mid-sentence;
  the language key during a dictation; partial display and the notification history.
- **Not testable here:** Windows and macOS behaviour. They get the code and a "never run" label.

## 7. Risks

| Risk                                                                           | Why it matters                                                       | Handling                                                                                     |
| ------------------------------------------------------------------------------ | -------------------------------------------------------------------- | -------------------------------------------------------------------------------------------- |
| `Session` text is worse than `Transcription` text                              | Users get worse output for a feedback feature                        | Phase 0 compares on real clips before anything else is built                                 |
| Re-decodes fall behind on slow CPUs                                            | Chunks queue up and the tail at release grows                        | `decode_rtf` and `low_cpu`; measure queue depth in phase 0; fall back to on-release          |
| Per-sentence paste races with a slow application that reads the clipboard late | A part could be pasted twice or the old clipboard restored too early | Reuse the existing wait-until-served step; restore once at the end; test in an Electron app  |
| Clipboard restore after a long dictation                                       | The user may copy something else during a 60 s dictation             | The existing `SelectionOwnerChanged` tracking already updates the saved text; verify in test |
| Partial text leaks into notification history or logs                           | Violates "never store transcripts"                                   | Partials are never logged above debug; notification route is gated on the history test       |
| Text already typed cannot be cancelled                                         | Surprising for a "cancel" key                                        | Documented; consider an explicit "undo last dictation" later (not in this plan)              |
| Higher CPU and battery use while speaking                                      | The app is meant to be light                                         | Measure in phase 0; document; `low_cpu` option                                               |
| The mode is untestable on two of three platforms                               | Code nobody can run                                                  | Windows and macOS only get the minimal `InsertStream`, labelled never run                    |

## 8. Decisions needed from the owner

1. **Scope:** partial display only, or partial display plus per-sentence insertion?
2. **Where to show partial text on GNOME.** The tooltip does not work (the extension's source never reads one): a replacing notification
   (subject to the history test), or nothing on GNOME?
3. **Default:** keep `on-release` as the default permanently, or switch to `live` once it has been used
   for a while?
4. **Windows and macOS overlays:** skip until someone can run them (recommended), or write them blind?

## 9. Estimated effort

Phase 0: a few hours. Phases 1–3: about a day. Phase 4: about half a day plus owner testing. Phase 5:
half a day to a day, mostly the display experiment. Docs: a couple of hours. These are guesses from
reading the code, not measurements.
