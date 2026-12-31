# Architecture — Vanuku Dictate

> **Status: M0, M1 and the Linux part of M2 are built; the rest is design.** Parts marked ✔ exist; the
> rest is a plan, and where a claim is unverified it says so. Read [README.md](../README.md) first for the goals.

This document records what we are building, how the pieces fit, which decisions are made, and which
are still open. It is meant to be edited as spikes answer the open questions. Ideas that are not part of this
design are kept apart in [Improvements.md](Improvements.md).

## Contents

1. [Scope](#scope)
2. [System overview](#system-overview)
3. [Components](#components)
4. [The dictation flow](#the-dictation-flow)
5. [Decoding modes](#decoding-modes)
6. [Threading model](#threading-model)
7. [Text insertion — the hard problem](#text-insertion--the-hard-problem)
8. [Hotkey capture](#hotkey-capture)
9. [Model management](#model-management)
10. [Configuration](#configuration)
11. [Technology choices](#technology-choices)
12. [Source layout](#source-layout)
13. [Reuse from the desktop app](#reuse-from-the-desktop-app)
14. [Performance and size budget](#performance-and-size-budget)
15. [Size options considered and not adopted](#size-options-considered-and-not-adopted)
16. [Security and privacy](#security-and-privacy)
17. [Risks and open questions](#risks-and-open-questions)
18. [Milestones and acceptance](#milestones-and-acceptance)
19. [Decision log](#decision-log)

## Scope

**In scope**

- Hold-to-talk (and optionally toggle) dictation into the focused application.
- TinyASR as the single recognizer, in language packs downloaded on demand.
- A single native binary: background process, tray icon, TOML config.
- Linux, then Windows, then macOS.
- A first-run flow that asks before downloading the default language pack and shows progress from
  the tray, so the app is usable without a terminal.

**Out of scope**

- Any other speech engine, any network inference, any LLM step.
- A settings window, transcript history, onboarding screens.
- Editing existing text ("replace selection", "delete that"). The desktop app has a notion of smart
  editing; this one does not.
- Mobile, browser and server builds.

## System overview

```mermaid
flowchart LR
    subgraph input[Input]
        HK[Hotkey listener]
        MIC[Microphone<br/>cpal]
    end
    subgraph core[Core]
        APP[App state machine]
        RS[Resampler<br/>rubato]
        ASR[ASR worker<br/>tinyasr]
    end
    subgraph output[Output]
        INS[Text inserter]
        TRAY[Tray icon]
        HUD[Overlay<br/>optional, later]
    end
    CFG[(config.toml)]
    MODELS[(model packs<br/>on disk)]

    HK -- down / up --> APP
    APP -- start / stop --> MIC
    MIC -- device-rate audio --> RS
    RS -- 16 kHz mono f32 --> ASR
    ASR -- Commit / Partial --> APP
    APP -- final text --> INS
    APP -- state --> TRAY
    APP -- partial text --> HUD
    CFG --> APP
    MODELS --> ASR
```

One process. No IPC, no child processes, no webview. All components are modules in one binary crate;
the box edges above are thread and channel boundaries, not process boundaries.

## Components

### App state machine

Owns the dictation lifecycle and is the only component that decides what happens next. Everything
else reports events to it and is told what to do.

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Preparing: key down
    Preparing --> Listening: model ready, buffered audio handed over
    Preparing --> Idle: key up, tap too short, or cancel (discard)
    Preparing --> Failed: model missing / mic error / buffer full
    Listening --> Finalizing: key up
    Listening --> Idle: cancel key or error (discard)
    Finalizing --> Idle: text queued for insertion
    Failed --> Idle: notified
```

Insertion is deliberately **not** a state of this machine. Once the text is final it is handed to the
inserter thread and the machine returns to `Idle`, so the user can start the next dictation while
the previous text is still being delivered. The inserter queues work in order and reports its
outcome asynchronously (see [Text insertion](#text-insertion--the-hard-problem)).

Rules the state machine enforces:

- **One dictation at a time.** A key down while in `Preparing`, `Listening` or `Finalizing` is
  ignored. A key down while an _insertion_ is still running starts a new dictation; it is not
  dropped.
- **Key up always wins.** A release during `Preparing` cancels cleanly rather than leaving a hot mic.
- **A short tap is not a dictation.** A press shorter than a minimum hold time (`min_hold_ms`,
  default 300) is discarded without inserting anything, which also makes an accidental brush of the
  key harmless.
- **Failures are visible.** `Failed` raises a tray notification; the app never silently does nothing.
- **The transcript is not lost.** If insertion fails, the text goes to the clipboard when that is
  safe, and otherwise is kept in memory for the tray's "Copy last dictation". The details, and the
  exceptions, are in [Clipboard hygiene](#clipboard-hygiene-applies-to-every-paste-path). (The
  desktop app follows the same rule; see its `CopiedInstead` error.)

### Audio capture and resampling

- `cpal` opens the default input device **on key down, immediately, before the model is ready, and
  closes it on key up**. The OS microphone indicator therefore tracks actual use, and no audio from
  before the key press is ever kept. Audio that arrives while the model is still loading is held in a
  bounded buffer and handed to the recognizer once it is ready, so the start of an utterance is not
  lost after the model was unloaded. The only audio at risk is the device's own start-up time;
  that is measured in M1. If the buffer fills before the model is ready, the dictation is cancelled
  with a notification instead of silently dropping speech.
- Devices rarely give 16 kHz mono. The callback downmixes to mono and `rubato` resamples to 16 kHz.
  The callback does no allocation-heavy work: it copies into a bounded queue and returns.
- A bounded queue with an explicit overflow policy (stop and report, as the desktop app does) is
  preferable to unbounded growth if the ASR thread falls behind.
- Output: 16 kHz mono `f32` in `[-1, 1]`, which is exactly what `tinyasr` takes. Samples are checked
  for NaN and infinity before they reach the model.

### ASR worker

Wraps `tinyasr`. Owns the loaded `Models` for the life of the loaded period and creates a `Session`
or `Transcription` per dictation. The wrapper isolates the rest of the app from TinyASR's API and is
the only module that imports it.

TinyASR facts the design depends on (from upstream's source and README, and from the integration
already done in the desktop app):

- `Models::load_file(model.tzf, silero_vad.onnx)` streams the recognizer from disk one tensor at a
  time; the files must be **uncompressed**. Packs are published as `.tzf.gz`, so we gunzip once at
  install time.
- `Models` is read-only after loading, and the upstream docs say one instance can serve several
  sessions. **The design does not depend on it being `Send` or `Sync`:** the ASR worker creates and
  owns `Models` on its own thread and never moves it, which is how the desktop app does it. The
  `Session` borrows `Models`, so the worker either keeps both in one structure (the desktop adapter
  uses the `self_cell` crate) or creates each session inside the function that holds the model. A
  process-wide `static` would only be a convenience, and is worth trying only if it compiles.
- `Models::set_threads(n)` runs the heavier steps on `n` threads; results are identical for any `n`.
- A `Session` is for **one language**, fixed at creation. Passing no language, several, or one the
  pack lacks is an error.
- A `Session` emits `Event::Commit` (final), `Event::Partial` (provisional), `Event::Replace`
  (rewrites all committed text, only when the optional paragraph model is loaded) and
  `Event::Eou` (diagnostic). **We do not load the paragraph model**, so `Replace` never occurs and
  committed text is append-only.
- `Transcription` decodes a finished recording in sentence-sized pieces using the full-context pass,
  with a beam width (default 4).

### Text inserter

Delivers final text to the focused application. This is the most platform-specific component and the
hardest part of the project; it has its [own section](#text-insertion--the-hard-problem).

### Hotkey listener

Reports key down and key up for one configured key. Per-platform backends, described in
[Hotkey capture](#hotkey-capture).

### Tray

An icon showing idle, listening and error states, with a small menu: pick language, reload config,
open config, copy last dictation, download model (when none is installed), quit. No window.

- **The language choice does not edit `config.toml`.** The user may have commented that file by hand,
  and rewriting it safely is hard. The tray's choice is saved in a small separate state file (see
  [Configuration](#configuration)) that overrides the config's default language.
- **Launch at login is not part of M2.** It needs its own per-platform work; it is tracked as
  [I-13](Improvements.md).

### Overlay (optional, later)

A small always-on-top, non-focus-taking strip showing partial text while listening. It is **not** on
the path to a working app. See the risks: on GNOME Wayland there is no supported way for a plain
client to place such a window, so the overlay may be unavailable there.

## The dictation flow

1. **Key down.** State `Idle → Preparing`.
2. **Prepare, in this order.** Open the microphone at once and start buffering audio. Then, if the
   model is not loaded, load it (see [Performance and size budget](#performance-and-size-budget) for
   the cost question). Create the TinyASR session or transcription for the configured language and
   hand it the buffered audio.
3. **Listen.** `Preparing → Listening`. Audio flows mic → resampler → ASR worker. In on-release mode
   the worker feeds the recognizer **as the audio arrives** and collects finished pieces, but holds
   them back; see [Decoding modes](#decoding-modes).
4. **Key up.** Stop and close the microphone, flush the resampler, tell the ASR worker the audio has
   ended. If the press was shorter than `min_hold_ms`, discard everything instead.
   `Listening → Finalizing`.
5. **Finalize.** The worker produces the last words. TinyASR pads the end with silence itself so the
   last word is written.
6. **Queue the insertion.** The final text goes to the inserter thread and the machine returns to
   `Idle`. The inserter delivers the text, falling back to the clipboard or a notification if it
   cannot.

**Cancellation.** A dictation is discarded, with nothing inserted, when the press is too short, when
the user presses the optional cancel key (see [Hotkey capture](#hotkey-capture)), when the tray's
cancel item is used, or when an error occurs. The app does **not** try to cancel when the target
window disappears: on Wayland a plain client cannot see which window has focus, so that signal does
not exist everywhere.

## Decoding modes

TinyASR offers two ways to decode, and they produce different user experiences. We plan to ship both
behind one config switch.

|                           | **On-release** (`Transcription`)                        | **Live** (`Session`)                             |
| ------------------------- | ------------------------------------------------------- | ------------------------------------------------ |
| When text appears         | After key up                                            | While speaking, a sentence at a time             |
| Accuracy                  | Best: full-context pass, beam search                    | Good: streaming pass, re-decoded at pauses       |
| Insertions per dictation  | **One**, atomic                                         | **Many**, one per committed piece                |
| Clipboard-based insertion | Safe: one paste                                         | Fragile: many pastes, each racing the target app |
| Partial text overlay      | Not applicable                                          | Yes                                              |
| Latency after key up      | Only the last piece, if decoding is incremental (below) | Near zero                                        |
| Complexity                | Low                                                     | Higher: needs a correct incremental inserter     |

**Decision: build on-release first (M1–M2), then live (M3).**

### On-release does not have to wait for the whole utterance

`Transcription` accepts audio in chunks and hands back finished pieces as they complete. In upstream's
source, `next()` returns `None` when no piece is ready and the audio has not ended, and a piece is cut
at a pause where the end-of-turn head says the speaker has finished. So the worker can:

1. push audio into the `Transcription` as it arrives;
2. after each push, call `next()` and **collect** any finished sentences, without inserting them;
3. on key up, call `finish()`, collect the last piece or two, and insert everything once.

The user still gets one atomic insertion, but the decoding of every sentence except the last happens
while they are still speaking. Post-release latency is then roughly the decode time of the final
piece, not of the whole recording.

This has now been **run** (M0, risk 5), with a narrower result than hoped. Pieces do come out while
audio is still arriving, but only once the decoder has heard a pause of about 1.5 s. A dictation
without such a pause is decoded entirely after key up. So incremental decoding is a free
optimisation worth keeping, not something the latency budget can rely on: the number to plan with
is the tail latency, about 0.04–0.06 s of decoding per second of unbroken speech (0.8–1.3 s for 21 s
measured). See [M0 status](#m0--foundations) for the figures.

Reasons for on-release first:

- It reaches a working product sooner and with the most accurate output.
- It makes non-Latin insertion tractable, because a single paste per dictation avoids the clipboard
  race that makes live insertion hard (see the next section).
- Upstream's figures put full-context decoding at tens of times faster than realtime on the devices
  it benchmarked. **Measured here (M0):** a real-time factor of 0.04–0.06 in a release build, about
  20× realtime, on one machine. If post-release latency for 10–20 second dictations proves
  noticeable in M2, live mode becomes more important and moves earlier.

In live mode only `Commit` words are inserted, so nothing ever needs to be un-typed. `Partial` words
go to the overlay and are discarded when the matching `Commit` arrives.

## Threading model

No async runtime. The app is a handful of long-lived threads connected by channels.

| Thread             | Owns                                                         | Talks to                                             |
| ------------------ | ------------------------------------------------------------ | ---------------------------------------------------- |
| **Main**           | Tray event loop, app state machine                           | everyone, by channel                                 |
| **Hotkey**         | Key listener (blocking read of input events, or the OS hook) | main: `KeyDown`, `KeyUp`                             |
| **Audio callback** | cpal stream (created by the OS audio system)                 | ASR worker: bounded queue of blocks                  |
| **ASR worker**     | `Models`, current `Session` or `Transcription`               | main: `Partial`, `Commit`, `Done`, `Error`           |
| **Inserter**       | The platform text-injection backend                          | receives text from main; reports success or fallback |

Notes:

- The ASR worker does the CPU-heavy work and may itself use up to four threads
  (`Models::set_threads`). A reasonable default is `min(available cores, 4)`, which is what the
  desktop integration uses.
- Insertion runs on its own thread so a slow or blocked target application cannot stall audio or
  recognition.
- Using one inserter thread also **serialises** insertions, which matters for live mode where
  commits must land in order.
- The model, once loaded, lives in the ASR worker. A load request and an unload timer are messages
  to that worker.
- Insertion is asynchronous. A new dictation can begin while the previous text is still being
  delivered; the inserter thread queues it behind the first.
- **macOS may need the inserter on the main thread.** Some `enigo` calls on macOS are believed to
  require it (unverified, from memory). If so, the inserter becomes a main-thread service on macOS
  and the tray runs there too. Check this in M5; it does not affect Linux or Windows.

## Text insertion — the hard problem

Hold-to-talk is only useful if the text arrives in whatever application the user is in, written in
the language they spoke. For Hindi, Marathi, Urdu and the other scripts TinyASR targets, **this is
harder than speech recognition.**

### What we already know

From the desktop app's Linux backend (`apps/desktop/src-tauri/src/insertion/uinput.rs`):

- It types through a virtual keyboard on `/dev/uinput`. That works in every window and raises no
  permission prompt, but it needs a one-time device grant.
- uinput carries **keycodes**, not characters. The compositor turns a keycode into a character using
  the user's current layout.
- The existing implementation only maps **US QWERTY** and refuses other layouts.
- **Non-Latin scripts cannot be expressed as keycodes at all.** The desktop app falls back to copying
  the text to the clipboard and asking the user to press Ctrl+V. For an app whose main use is Hindi
  dictation, that fallback would be the normal path, which is not acceptable.

Windows and macOS are easier: both accept Unicode strings directly (`SendInput` with
`KEYEVENTF_UNICODE`, and `CGEventKeyboardSetUnicodeString`), and the desktop app already reaches
them through `enigo`.

### Strategies for Linux

All of these are candidates. Two rows now have a measured result on GNOME (see the spike results
below); the others reflect our understanding and are **unverified**. The portal also supplies the
Ctrl+V key press, so the paste strategy needs no `/dev/uinput` where the portal exists.

| Strategy                                             | Works on                                                        | How                                                                                   | Drawbacks                                                                                                                                                                                                                                 |
| ---------------------------------------------------- | --------------------------------------------------------------- | ------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Clipboard + synthesised paste**                    | Any environment where we can set the clipboard and press Ctrl+V | Set the clipboard to the text, send Ctrl+V, restore the old clipboard                 | **Tested on GNOME with the portal clipboard and portal Ctrl+V: works for all scripts.** Overwrites the clipboard briefly; restoring races the target app; a terminal wants Ctrl+Shift+V; `wl-copy` works but steals focus for about 60 ms |
| **X11 keysym injection**                             | X11 and Xwayland                                                | Remap an unused keycode to the needed Unicode keysym through XTest, press it, restore | X11 only; Wayland-native windows do not receive it                                                                                                                                                                                        |
| **Wayland virtual keyboard with a generated keymap** | Compositors implementing the virtual-keyboard protocol          | Upload a keymap containing the characters needed, then press the keys                 | We believe GNOME's compositor does not implement it, so it would miss the most common desktop                                                                                                                                             |
| **RemoteDesktop portal keysym injection**            | Desktops that provide the portal                                | Send Unicode keysyms through the portal                                               | **Tested on GNOME: does not work for non-Latin text** (characters dropped); ASCII works but is slow. The permission prompt is a one-time cost once the restore token is stored (see the spike results)                                    |
| **Input-method engine (IBus / fcitx)**               | Where the user selects our engine                               | Commit text through the input-method framework                                        | Heavy; the user must switch input method; the largest implementation                                                                                                                                                                      |

### Spike results: GNOME on Wayland (2026-12-30)

The spike was `spikes/insertion_portal.py`, a throwaway Python script (removed from the tree; it is in
the git history up to commit `7d28cd5`) that
opens its own test window and injects input **only while that window is active** (it checks before
every key). It tried three methods against four texts (Hindi with conjuncts and matras, Marathi, Urdu
in right-to-left script, and mixed Latin and Devanagari with digits). A result is a pass only if the
text box then held exactly the expected text. Machine: GNOME Shell 51.2 on Wayland, GTK 4.24, RemoteDesktop
portal v2, Clipboard portal v1, IBus running with the `us` layout. One machine, one toolkit.

| Method                                                                | Native Wayland window | X11 (XWayland) window | Time per text |
| --------------------------------------------------------------------- | --------------------- | --------------------- | ------------- |
| **Portal keysym typing** (one Unicode keysym per character)           | **0 of 4**            | **0 of 4**            | under 0.2 s   |
| **`wl-copy`, then Ctrl+V through the portal**                         | 4 of 4                | 4 of 4                | about 0.15 s  |
| **Portal clipboard (`SetSelection`), then Ctrl+V through the portal** | **4 of 4**            | **4 of 4**            | about 0.2 s   |

What it showed:

- **Portal clipboard plus Ctrl+V works for every script tried, in both window types, in about a
  fifth of a second, including a 0.15 s wait before the paste.** The text arrived exactly, including conjuncts, Urdu right-to-left text and
  mixed scripts. This is the route to build on GNOME.
- **Typing Unicode keysyms does not work for non-Latin text on this GNOME.** ASCII characters
  arrived and nearly every Devanagari and Arabic-script character was silently dropped
  (`Hello  123, ok!`). **The compositor drops them, not the text widget:** a key-event logger on the
  window received only 4–17 of the 19–40 key events sent, and almost none of the non-ASCII ones, so
  they never reached GTK or the input method. Adding 20–80 ms between keys changed nothing. Latin-1
  characters beyond ASCII were not tested.
- **This contradicts the project
  [Speed of Sound](https://github.com/zugaldia/speedofsound)**, which types through the same portal
  call with `Gdk.unicodeToKeyval` keysyms and states that CJK and Arabic work. Its source also has a
  `typingDelayMs` setting for "dropped characters". Their claim was not run here, so the difference
  may be the GNOME version (this machine has Shell 51.2), the receiving toolkit, or the portal
  backend. It means **typing may work on some desktops and fail on others, which is a reason to
  prefer the clipboard route that passed everywhere tried.**
- **`wl-copy` works, with a side effect.** On GNOME it takes keyboard focus for about 50–70 ms, so a
  paste sent immediately afterwards goes nowhere (the first attempt failed for this reason). It
  passes only if the sender waits for focus to return. That is a visible flicker and a race, so it
  is a fallback, not the plan.
- **The permission is remembered.** The first run showed GNOME's dialog (6.6 s until it was allowed).
  Every later run started the session in 0.0 s with no dialog, using a restore token that the portal
  returned and the script stored. **This is the reason the desktop app dropped the portal:** its
  input library, `enigo`, never stored the token, so GNOME asked on every launch (commit `e1887c0`).
  Storing and replaying the token ourselves removes that cost, at least on GNOME. The token is a
  small file of permission, kept in the user's cache directory with mode `0600`.
- **The saved permission survives the dialog stealing focus.** The dialog itself took focus from the
  test window, which is why the first run's results had to be discarded and the script now waits for
  focus before each attempt. A real app must do the same: never type while a dialog has focus.

**What the spike does not show.** Treat these as open, not as passed:

- **KDE Wayland and X11 sessions** were not run; only GNOME is available on this machine. The script
  runs unchanged elsewhere and prints the same table.
- **Other toolkits and applications**: Qt, Firefox, Chrome and Electron, LibreOffice, and above all
  **terminals**, which paste with Ctrl+Shift+V. Only a GTK 4 text view was tested.
- **Restoring the user's clipboard.** The spike overwrites it and never restores it. The Clipboard
  portal has a `SelectionRead` call that could save the old contents, but it was not tried, and the
  race with the target application (see [Clipboard hygiene](#clipboard-hygiene-applies-to-every-paste-path))
  is untouched by this result.
- **Whether GNOME keeps the permission across reboots, logouts and updates**, and what happens when
  the user revokes it. One day of use cannot answer that.
- **Whether the portal's Ctrl+V reaches an application that is not focused** is irrelevant by design
  (input goes to the focused window), but a focus change between key up and paste would send the
  text to the wrong place; the inserter must check before it pastes.

### Decision (provisional, updated after the spike)

1. **Linux, where the RemoteDesktop and Clipboard portals exist (GNOME, KDE): use the portal for
   everything.** Open one session at start-up with keyboard and clipboard enabled, store and replay
   its restore token, and insert each dictation by setting the portal clipboard and sending Ctrl+V.
   This needs no root grant and no `uinput`. A single paste per dictation also keeps the restore
   race manageable.
2. **Latin-only text** may use portal keysym typing, which passed for ASCII and never touches the
   clipboard. Whether it is worth a second code path, given that the clipboard path is faster and
   works for everything, is a question for M2.
3. **`uinput` stays as the fallback** for compositors with no RemoteDesktop portal, because it works
   in every window once the one-time device grant is made. Non-Latin text there falls back to the
   clipboard with a notification, as the desktop app does now.
4. **Terminals** need Ctrl+Shift+V. The inserter must decide per focused application, which the
   portal cannot tell it. Provisional answer: a small configurable list of terminal application
   identifiers, with plain Ctrl+V as the default. Untested.
5. Before M2 is closed, repeat the spike on **KDE Wayland and an X11 session** and in a Qt app, a
   browser text field and a terminal, and write the results here.
6. **Live mode (M3) is gated on insertion.** With the clipboard path at about 0.1 s per paste, live
   mode inserts once per _sentence_ (each `Commit`) rather than per word.

### Clipboard hygiene (applies to every paste path)

- Save the existing clipboard contents, set ours, paste, then restore **after a delay** and only if
  the clipboard still holds our text. Never restore blindly.
- If the clipboard holds something we cannot round-trip (an image, files, other non-text data), **do
  not write to it at all.** We cannot restore it, so pasting would destroy it. Instead:
  - try a direct typing path if one exists for this text and environment;
  - otherwise show a notification saying the text could not be inserted, and keep it for the tray's
    "Copy last dictation", which the user chooses to do themselves.
- When insertion fails and the clipboard is empty or holds only text, put the dictated text on the
  clipboard and tell the user to paste it. That is a deliberate write, made because there is nothing
  to lose.
- **"Copy last dictation" is backed by memory only.** The most recent dictation is held in RAM, solely
  so a failed insertion is recoverable. It is never written to disk and is dropped on quit. This is
  the single exception to "no transcript storage" in [Security](#security-and-privacy).
- Mark our own clipboard write so clipboard managers can skip it, where the platform allows it.

## Hotkey capture

Hold-to-talk needs **key down and key up as separate events**, observed globally, without stealing
the key from the focused window.

| Platform    | Mechanism                                                                                                       | Notes                                                                                                                                                                                                                                                                                                               |
| ----------- | --------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| **Linux**   | The GlobalShortcuts portal where it exists (spiked on GNOME); otherwise read `evdev` devices under `/dev/input` | The portal needs no device access but its release signal is not guaranteed (see the spike results below). `evdev` works on X11 and Wayland because it is below the display server, but needs read access to input devices; the desktop app solves that with a udev `uaccess` rule applied behind one polkit prompt. |
| **Windows** | Low-level keyboard hook (`WH_KEYBOARD_LL`)                                                                      | Not implemented in the desktop app. `tauri-plugin-global-shortcut` reports presses but not releases, which is why hold-to-talk is Linux-only there today.                                                                                                                                                           |
| **macOS**   | Quartz event tap (`CGEventTap`)                                                                                 | Not implemented in the desktop app. Needs the Input Monitoring permission.                                                                                                                                                                                                                                          |

### Spike results: GlobalShortcuts portal on GNOME (2026-12-30)

`spikes/hotkey_portal.py` (also in the git history up to `7d28cd5`) bound one shortcut through the
`org.freedesktop.portal.GlobalShortcuts` interface and measures the `Activated` and `Deactivated`
signals. To need nobody at the keyboard it presses the keys itself through the RemoteDesktop
portal, so these are **synthetic key events through the compositor, not a physical keyboard**.
Machine: GNOME Shell 51.2, xdg-desktop-portal 1.22.1, xdg-desktop-portal-gnome 51.0, portal v2.

**Requirements discovered.**

- A host (not sandboxed) app has no app id, and the portal answers every call with "An app id is
  required". The app must call `org.freedesktop.host.portal.Registry.Register` as the **first**
  portal call on a **fresh D-Bus connection**; a connection that has already talked to the portal
  (GTK does this at start-up) is refused ("Connection already associated with an application ID").
- The id must match an installed **desktop entry** (`<app-id>.desktop`), or registration fails with
  "App info not found". So the app has to install one, which a packaged app does anyway.
- The first `BindShortcuts` for a shortcut shows an approval dialog in GNOME Settings. After that the
  same call returns in about 0.2 s with no dialog. **The trigger is whatever the user approved;**
  our preferred trigger is only a suggestion, and a rebind with a different suggestion kept the
  original. The app must show the granted `trigger_description`, not assume its own choice.

**What the compositor sends** (Ctrl+Alt+Space, six trials):

| Trial                                    | `Activated` | `Deactivated` | Press to `Activated` | Release to `Deactivated` |
| ---------------------------------------- | ----------- | ------------- | -------------------- | ------------------------ |
| Tap, 60 ms                               | 1           | 1             | 7 ms                 | 5 ms                     |
| Hold 0.4 s                               | 1           | 1             | 3 ms                 | 5 ms                     |
| Hold 1.5 s                               | **35**      | 1             | 4 ms                 | 5 ms                     |
| Hold 4 s                                 | **118**     | 1             | 2 ms                 | 4 ms                     |
| Hold 1.5 s, **modifiers released first** | 35          | **0**         | 4 ms                 | **never**                |
| Hold 1.5 s, main key released first      | 35          | 1             | 3 ms                 | 8 ms                     |

What it means:

- **Press and release both arrive, within a few milliseconds.** Hold-to-talk is feasible without any
  device access.
- **`Activated` repeats** at about 25 to 30 per second while the key is held, because it follows the
  keyboard's auto-repeat. The app must act only on the first one and ignore the rest until
  `Deactivated`.
- **`Deactivated` is not guaranteed.** If the modifiers are released before the main key, which is
  how people often let go of a chord, no `Deactivated` is sent at all. An app that waits for it would
  keep recording until stopped some other way. The repeats do stop, so a **watchdog** can treat "no
  `Activated` for a while" as a release. But the first repeat only arrives after the keyboard's
  repeat delay (500 ms by default, configurable), so a quick modifiers-first release has no signal
  for that long. The watchdog threshold must exceed the repeat delay, which makes this path slow
  (about half a second or more), and it is the weakest point of the design.
- A bare single key such as F9 would avoid the ordering problem, but **was not tested**: the second
  binding needed another approval dialog, which timed out. Neither were a physical keyboard, KDE,
  or what happens when another window has focus.
- The portal grabs the chord in the compositor, so the focused window should not receive it. That
  would remove the "a chord types a space" objection below, but I did not check that the test window
  was not also sent the keys.

Design points:

- **With `evdev` the hotkey is a lone modifier by default** (Right Ctrl). A listener can observe a
  key but not swallow it on every platform, so a chord such as Ctrl+Shift+Space would also type a
  space into the user's document. A modifier on its own types nothing. This follows the desktop
  app's reasoning. **The portal cannot bind a lone modifier**, so on the portal path the user's
  trigger is a chord or a bare key, chosen in the desktop's own dialog.
- **Toggle mode** (press once to start, again to stop) is a config option for users who cannot hold a
  key.
- **Cancelling.** Pressing `Esc` to cancel would not work: a listener can observe a key but not
  swallow it, so `Esc` would also reach the focused application (closing a dialog, leaving a text
  editor's insert mode). The same reasoning that makes the hotkey a lone modifier applies here. So:
  - a press shorter than `min_hold_ms` is discarded automatically (default 300 ms), which covers
    accidental taps;
  - an optional `cancel_key` can be set for users who want to abort a long dictation mid-way. It
    defaults to **none**, and the documentation must say that the chosen key also reaches the focused
    application, so a rarely used key is the right choice;
  - the tray has a "Cancel" item as a fallback.
    This is a provisional design, to be confirmed with real use in M2.
- **Privacy:** reading the keyboard is as sensitive as it sounds. The listener acts on the configured
  key only and stores, logs and transmits nothing else. We should say plainly that the grant is to the
  user account, so other programs that user runs could do the same.

## Model management

Models are **not bundled** and not committed to this repository.

### Catalog

A small table compiled into the binary: pack id, file name in upstream's repository, size, and the
SHA-256 of the file as downloaded. All entries are pinned to a **specific Hugging Face revision**, so a
later push upstream cannot change what users receive.

| Pack         | File                                          | Status                                                 |
| ------------ | --------------------------------------------- | ------------------------------------------------------ |
| `hi-mr-ur`   | `models/hi-mr-ur.tzf.gz` (31,845,582 bytes)   | Checksum known and verified in the desktop integration |
| `silero_vad` | `models/silero_vad.onnx.gz` (1,936,861 bytes) | Checksum known and verified                            |
| other packs  | `models/<pack>.tzf.gz`                        | Added one at a time after their checksum is verified   |
| `tinylid`    | `models/tinylid.bin.gz` (3,877,996 bytes)     | Optional; only if language auto-detect is adopted      |

The desktop app already downloads exactly the first two entries, pinned to Hugging Face revision
`0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`, and the `hi-mr-ur` pack unpacks to about 43 MB.

### Install protocol

The same protocol the desktop app uses, minus Tauri:

1. Stream the download to `<name>.part`, hashing as it goes.
2. On completion compare the SHA-256 to the catalog. On mismatch delete the `.part` and fail.
3. Gunzip to `<name>.unpacked`, delete the `.part`, rename the unpacked file into place.
4. A model is "installed" only when the final, unpacked file exists. An interrupted download can
   therefore never be mistaken for a usable model.

### Where files live

`$XDG_DATA_HOME/vanuku-dictate/models/<pack>/` on Linux, with the platform equivalents elsewhere.

### First run

A tray application has no terminal, so installing the first model must not require one.

1. On startup, if the configured pack is not installed, the tray icon shows a "model needed" state
   and the menu offers **Download model (about 34 MB)**. The app does **not** start downloading by
   itself: the download is the one network request the app makes, and the user is told so first.
2. A desktop notification carries the same prompt where the platform supports notification actions.
   The tray item is the dependable path.
3. Progress is shown in the tray tooltip and icon. A failed or cancelled download leaves no installed
   model (see the install protocol above) and can simply be started again.
4. Until a model is installed, pressing the hotkey raises the same notification, so the user is never
   left with a key that does nothing.

`vanuku-dictate models` does the same from a terminal, for scripts and for people who prefer it.

### Loading and unloading

The loaded model is the dominant memory cost. The default policy is to **load on first use and unload
after N minutes idle** (configurable; `0` keeps it resident). The cost of the first dictation after an
unload is the model load time, which we have **not measured**; the M0 benchmark records it. If it is
long, the default flips to keeping it resident and the tray exposes an "unload now" item. Either way
the first words of a dictation are not lost, because audio is buffered while the model loads (see
[Audio capture](#audio-capture-and-resampling)).

## Configuration

A single TOML file at `$XDG_CONFIG_HOME/vanuku-dictate/config.toml`, created with commented defaults on
first run and re-read when the tray's "reload" item is chosen. Illustrative shape; not final:

```toml
[hotkey]
key = "RightCtrl"          # a lone modifier by default
mode = "hold"              # "hold" or "toggle"
min_hold_ms = 300          # shorter presses are discarded
cancel_key = "none"        # optional; this key also reaches the focused app

[recognition]
pack = "hi-mr-ur"
language = "hi"            # must be one of the pack's languages
decoding = "on-release"    # "on-release" or "live"
threads = 4                # 0 = automatic
unload_after_minutes = 5   # 0 = never

[insertion]
method = "auto"            # "auto", "type", "paste"

[ui]
overlay = false
```

Validation: an unknown key, a language the pack lacks, or an unsupported decoding mode is a **startup
error with a message that names the field**, not a silent default.

**The state file.** Choices made from the tray, currently only the language, are kept in a separate
`state.toml` in the same directory. The app owns that file and the user does not need to edit it.
When it sets a language, that overrides the `language` in `config.toml`, and the tray shows which
one is active. This keeps the app from ever rewriting a file the user has edited and commented by
hand.

## Technology choices

Versions are given only where the desktop app already pins them and has built with them. Everything
else is a candidate until its spike passes.

| Concern              | Choice                                                                                                | Alternatives considered                                        | Reasoning                                                                                                                                               |
| -------------------- | ----------------------------------------------------------------------------------------------------- | -------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Language             | Rust, edition 2024                                                                                    | —                                                              | TinyASR requires edition 2024, so a stable toolchain from 1.85                                                                                          |
| ASR                  | `tinyasr` (vendored)                                                                                  | `parakeet-rs` + `ort`; `whisper.cpp` bindings                  | The whole point of this app; no runtime dependencies                                                                                                    |
| Audio                | `cpal` 0.18 (built, M1; ALSA backend on Linux)                                                        | `rodio` (playback-oriented), `pipewire` bindings               | Cross-platform. On Linux it links `libasound`, which PipeWire and PulseAudio systems serve through their ALSA plugins                                   |
| Resampling           | `rubato` 5 with `audioadapter-buffers` (built, M1)                                                    | `rubato` 0.16 (what the desktop app pins); hand-written linear | Fixed ratio, so the FFT resampler; `process_all` converts a whole recording in one call. Version 5 because this crate is independent of the desktop pin |
| Hotkey (Linux)       | GlobalShortcuts portal through `zbus` (spiked on GNOME); `evdev` 0.13 as the fallback                 | X11 grabs, compositor shortcuts                                | The portal needs no device access; `evdev` sees key release on Wayland and X11 alike, below the compositor                                              |
| Hotkey (Win, mac)    | `windows` crate hook, `core-graphics` event tap, or `rdev`                                            | `global-hotkey` (no release)                                   | To be chosen in M4 and M5                                                                                                                               |
| Insertion (Linux)    | RemoteDesktop and Clipboard portals through `zbus` (spiked on GNOME); `evdev` uinput as the fallback  | `ydotool`, `wtype` as subprocesses                             | No subprocess dependence; the permission is stored once and reported clearly                                                                            |
| Insertion (Win, mac) | `enigo` 0.6                                                                                           | raw `SendInput` / CGEvent                                      | Already works in the desktop app                                                                                                                        |
| Clipboard            | `arboard` 3                                                                                           | `wl-clipboard-rs`, shelling out                                | Already used; Wayland behaviour to be tested                                                                                                            |
| Tray (Linux)         | Hand-written StatusNotifierItem and dbusmenu on `zbus` (built)                                        | `tray-icon`                                                    | `tray-icon` needs GTK on Linux, which defeats the purpose                                                                                               |
| Tray (Win, mac)      | Windows: `Shell_NotifyIconW` through `windows-sys` (built, never run); macOS: `tray-icon` (candidate) | `trayicon-rs`                                                  | Maintained by the Tauri team                                                                                                                            |
| D-Bus                | `zbus` 5                                                                                              | `dbus` (links libdbus)                                         | Pure Rust; already in the desktop tree                                                                                                                  |
| HTTP                 | `ureq` 3 with rustls on the `ring` provider (built, M0)                                               | `reqwest` + `tokio`; rustls on `aws-lc-rs`                     | No async runtime; `ring` avoids cmake and a bigger binary                                                                                               |
| WAV files            | `hound` (built, M0)                                                                                   | hand-written parser                                            | Small, handles 16/24/32-bit and float                                                                                                                   |
| Hashing, gzip        | `sha2` 0.10, `flate2`                                                                                 | —                                                              | Same as the desktop app                                                                                                                                 |
| Config               | `serde` + `toml`                                                                                      | JSON, hand-rolled                                              | Human-editable, comments allowed                                                                                                                        |
| Errors               | `thiserror` for modules, a single top-level error for the binary                                      | `anyhow` everywhere                                            | Typed errors where callers branch on them                                                                                                               |
| Logging              | `log` + a minimal logger                                                                              | `tracing`                                                      | Fewer dependencies; no structured spans needed                                                                                                          |
| Concurrency          | `std::thread`, `std::sync::mpsc` or bounded channels                                                  | `tokio`                                                        | Nothing here benefits from async                                                                                                                        |

### Build profile

- `opt-level = 3` for `tinyasr` in **every** profile, including dev. Its kernels are written for the
  optimizer; unoptimized they are too slow to dictate with. The desktop app already sets this.
- Release: `lto = "thin"` or `"fat"`, `codegen-units = 1`, `strip = true`, `panic = "abort"`. Whether
  `panic = "abort"` is acceptable depends on the audio callback and hotkey threads, which must not
  take the process down silently; decide in M2.
- CI enforces a **binary-size ceiling** so the "lightweight" claim cannot rot.

## Source layout

One crate with a thin binary, modules by concern, platform code behind `cfg`. **Marked ✔ = exists
today (M0); everything else is planned** and gets created with its milestone, not before.

```
apps/lite/
├── Cargo.toml                  ✔ its own workspace root (`[workspace]`), so Cargo never looks upwards
├── Cargo.lock                  ✔
├── rust-toolchain.toml         ✔ stable
├── README.md, AGENTS.md                          ✔
├── docs/                                         ✔ Architecture.md and Improvements.md (this file)
├── vendor/tinyasr/             ✔ unmodified upstream source + VENDORED.md (see "Reuse")
└── src/
    ├── lib.rs                  ✔ the library; main.rs stays thin so everything is testable
    ├── main.rs                 ✔ entry point
    ├── cli.rs                  ✔ subcommands, including `run`, `setup`, `doctor`, `insert-test`
    ├── error.rs                ✔ one error type for the crate
    ├── paths.rs                ✔ data directory
    ├── config.rs               ✔ config.toml: load, validate, defaults
    ├── hold.rs                 ✔ press/release state machine with the release watchdog, and per-press edge detection (pure, unit-tested)
    ├── platform.rs             ✔ the seam: Hotkey, Event, Status, and the Inserter and Ui traits a platform supplies
    ├── daemon.rs               ✔ the dictation loop, written once for every platform: hold, cancel, language, worker thread
    ├── instance.rs             ✔ one daemon at a time (file lock holding the process id), and `stop`
    ├── state.rs                ✔ state.toml: the language picked at run time (never rewrites config.toml)
    ├── triggers.rs             ✔ shortcut syntax, key-chord tracking and text-to-keystrokes, pure so Linux tests them (used by Windows)
    ├── logging.rs              ✔ tiny stderr logger, level from VANUKU_DICTATE_LOG
    ├── audio/
    │   ├── mod.rs              ✔ WAV reading and writing
    │   ├── capture.rs          ✔ cpal stream, downmix, capped buffer, start-up timing
    │   └── resample.rs         ✔ rubato wrapper, whole recording to 16 kHz mono
    ├── app.rs                  ✔ Linux commands: `run`, `setup`, `doctor`, `insert-test`
    ├── linux/                  ✔ Linux desktop plumbing, all through D-Bus portals (zbus)
    │   ├── portal.rs           ✔ connect and register, Request/Response helper
    │   ├── shortcuts.rs        ✔ GlobalShortcuts portal: the four shortcuts as platform events
    │   ├── tray.rs             ✔ StatusNotifierItem icon plus dbusmenu menu (language, Quit), written on zbus
    │   ├── mod.rs              ✔ `start()` returns a platform::Session
    │   ├── typist.rs           ✔ RemoteDesktop + Clipboard portals: set clipboard, press Ctrl+V, saved permission
    │   ├── notify.rs           ✔ desktop notifications
    │   ├── settings.rs         ✔ key-repeat settings used by the release watchdog
    │   └── desktop.rs          ✔ .desktop entry and autostart
    ├── windows/                ✔ compiles, never run: hotkey hook, SendInput typing, tray, autostart, commands
    ├── asr/
    │   ├── mod.rs              ✔
    │   ├── engine.rs           ✔ the only module that imports tinyasr; takes a ModelInput
    │   ├── catalog.rs          ✔ pack table: files, sizes, SHA-256, pinned revision (data only)
    │   ├── install.rs          ✔ the install protocol: verify, gunzip, atomic rename
    │   ├── fetch/
    │   │   ├── mod.rs          ✔ trait Fetcher
    │   │   └── http.rs         ✔ in-process HTTPS client (the default, and for now the only one)
    │   └── source/
    │       ├── mod.rs          ✔ trait ModelSource, enum ModelInput
    │       └── disk.rs         ✔ packs installed under the data directory (the only one for now)
    ├── input/                  (M4, M5; Linux uses linux/shortcuts.rs, with evdev as an unbuilt fallback)
    │   ├── mod.rs              KeyEvent, listener trait
    │   ├── windows.rs
    │   └── macos.rs
    ├── insert/                 (M4, M5; Linux uses linux/typist.rs; clipboard restore and the uinput fallback are unbuilt)
    │   ├── mod.rs              Inserter trait, capabilities, fallback to clipboard
    │   ├── clipboard.rs        save, set, paste, conditional restore
    │   ├── windows.rs
    │   └── macos.rs
    └── ui/                     (M2, later)
        ├── tray.rs
        └── overlay.rs
```

Subcommands, so each stage can be run and debugged alone (this is how M0 and M1 are tested):

| Command                            | Purpose                                                               |
| ---------------------------------- | --------------------------------------------------------------------- |
| `vanuku-dictate run`               | ✔ The daemon: hotkey, mic, recognition, insertion (Linux)            |
| `vanuku-dictate setup`             | ✔ One-time: config, model, desktop entry, autostart, permissions     |
| `vanuku-dictate insert-test`       | ✔ Paste a sample Hindi sentence after a countdown                    |
| `vanuku-dictate transcribe <file>` | ✔ Decode a recording and print the text                              |
| `vanuku-dictate record`            | ✔ Record until Enter, then transcribe (M1)                           |
| `vanuku-dictate devices`           | ✔ List microphones                                                   |
| `vanuku-dictate models`            | ✔ List, install, remove packs (`verify` is not built yet)            |
| `vanuku-dictate bench`             | ✔ Report real-time factor, load time and memory (Linux)              |
| `vanuku-dictate start`             | ✔ Run the daemon in the background (Linux)                           |
| `vanuku-dictate stop`              | ✔ End the running daemon (Linux)                                     |
| `vanuku-dictate autostart on\|off` | ✔ Start the daemon at login, or stop doing so (Linux)                |
| `vanuku-dictate doctor`            | ✔ Check session, config, model, portals, permission, mic, key repeat |

`doctor` matters: on Linux, most failures are a missing one-time grant, and the desktop app learned
to report exactly what is missing instead of failing silently.

### Seams kept open for the size options

The two options in [Size options considered and not adopted](#size-options-considered-and-not-adopted)
are **not implemented and must not be**. The structure is arranged so that, if the owner reopens
either one, it is a small addition rather than a rewrite. The principle: **build the seams, not the
options.** Each seam is a trait with exactly one implementation today.

| Seam                                                       | Today                                       | A future option would add                  | Option |
| ---------------------------------------------------------- | ------------------------------------------- | ------------------------------------------ | ------ |
| `trait Fetcher` in `asr/fetch/`                            | `HttpFetcher` (in-process HTTPS)            | `CurlFetcher`                              | A      |
| `trait ModelSource` and `enum ModelInput` in `asr/source/` | `DiskSource`                                | `EmbeddedSource`                           | B      |
| Cargo features                                             | `default = ["fetch-http"]` and nothing else | `fetch-curl`, `embed-model`                | A, B   |
| Build script                                               | none                                        | `build.rs` that embeds and checks one pack | B      |

The seams, in sketch form (illustrative; the real signatures are decided when M0 is written):

```rust
/// Streams a URL into a writer. It never buffers the whole file, and it never verifies:
/// verification belongs to `install`, so every Fetcher gets it for free.
pub trait Fetcher {
    fn fetch(
        &self,
        url: &str,
        sink: &mut dyn std::io::Write,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> Result<(), FetchError>;
}

/// Where a loadable model comes from.
pub trait ModelSource {
    fn open(&self, pack: &PackId) -> Result<ModelInput, SourceError>;
}

/// What the engine needs, whichever way it was obtained. TinyASR can load from
/// either: `Models::load_file` (streams from disk) and `Models::load` (from bytes).
pub enum ModelInput {
    Files { asr: PathBuf, vad: PathBuf },
    Bytes { asr: Vec<u8>, vad: Vec<u8> },
}
```

Rules that keep the seams honest:

- **Verification lives in `install.rs`, never in a `Fetcher`.** `install` hands the fetcher a writer
  that hashes as it writes. A new fetcher therefore cannot weaken the checksum, because it never
  sees it.
- **`engine.rs` accepts a `ModelInput`** and is the only code that calls TinyASR's loaders. It does
  not know or care where the bytes came from.
- **`catalog.rs` is data only.** It holds no download logic, so a second way to obtain a pack does not
  touch it.
- **Contract tests are written against the traits, not the implementation.** One shared test suite
  checks that any `Fetcher` stops cleanly on error, reports non-decreasing progress, and that a
  checksum mismatch or interrupted transfer never leaves an installed model. Today it runs against
  `HttpFetcher`; a future fetcher plugs into the same suite.
- **`default` features never change.** A CI check fails if `default` contains anything other than
  `fetch-http`, which is what stops a reserved option being switched on by accident.

**Reserved slots — do not create these files or features yet.** Creating them would be implementing
the options. They are listed so their eventual place is already agreed:

```
apps/lite/
├── build.rs                    option B: embeds one pack, verifies its SHA-256 at build time
├── embedded/                   option B: the .tzf.gz to embed. Git-ignored, never committed
└── src/asr/
    ├── fetch/curl.rs           option A: CurlFetcher
    └── source/embedded.rs      option B: EmbeddedSource

features: fetch-curl, embed-model
```

What each option would involve, so a future decision is made on facts:

- **Option A, `curl`.**
  - `CurlFetcher` runs the system `curl` with arguments passed directly (never through a shell),
    reads its standard output as the stream, and returns it through the same `Fetcher` trait.
    Because our process reads that stream, **checksum verification is unchanged**.
  - URLs come only from the catalog's constants, never from user input.
  - The costs are the ones already recorded: a runtime dependency, differences in proxy, certificate
    and version behaviour between machines, and errors that arrive as exit codes and text.
  - `fetch-http` and `fetch-curl` would be mutually exclusive, enforced with `compile_error!`, and
    TLS dependencies would be gated behind `fetch-http` so the saving is real.
- **Option B, embedding.**
  - `build.rs` takes the path of one `.tzf.gz` from an environment variable, verifies its SHA-256
    against `catalog.rs`, and fails the build on a mismatch.
  - `EmbeddedSource` yields that one pack. The config's `pack` is then restricted to it, and
    `models install` for anything else reports that this is an offline build.
  - Two ways to load, to be chosen by measurement: **unpack once into the cache directory** and load
    from disk (low memory, writes about 43 MB on first run, still no network), or **unpack into
    memory** and load from bytes (nothing written, but the whole unpacked model is held in RAM at load
    time; the cost is unmeasured). The first is the likely choice.
  - It is a separate release artifact with its own name and its own size ceiling, never the default
    build.
- **Either option** needs the feature combinations checked in CI (`cargo check` for each) so a
  combination cannot silently stop compiling.

If any of this appears in the tree **before** the owner has reopened the decision, treat it as a
mistake and ask whether to roll it back, as the warning in the size-options section says.

## Reuse from the desktop app

> **Note (2026-12-30):** `apps/desktop` has been removed from the tree. The paths below point
> into its last commit in the git history, not into the working copy.

The desktop app has 2,000+ lines of platform code that this project needs, written and debugged
already:

| Desktop module                                 | Reuse here                                                 |
| ---------------------------------------------- | ---------------------------------------------------------- |
| `audio/capture.rs`, `audio/resample.rs`        | Near-direct, minus Tauri types                             |
| `hotkey.rs` (evdev hold-to-talk)               | Near-direct for Linux                                      |
| `insertion/uinput.rs`, `insertion/setup.rs`    | Linux Latin typing and the device grant                    |
| `insertion/paste.rs`, `windows.rs`, `macos.rs` | Windows and macOS via `enigo`                              |
| `transcribe/tinyasr.rs`                        | The shape of the TinyASR wrapper, including event handling |
| download and gunzip in `transcribe.rs`         | The install protocol                                       |

**Decision: copy and adapt, do not share a crate yet.** The desktop code is entangled with `tauri`,
`tokio` and `async_trait`; extracting a shared crate first would delay M0 and risk destabilising a
working app. Once Vanuku Dictate's modules settle, a shared crate can be extracted deliberately.

### Independence

**Vanuku Dictate does not depend on the desktop app or on anything outside `apps/lite`.** Reuse means
reading the desktop code and copying what is useful; it never means a `path` dependency, a shared
folder or a shared lock file. Concretely:

- `apps/lite/Cargo.toml` has its own `[workspace]` table, so Cargo treats this folder as a workspace
  root and never merges it with another manifest.
- It has its own `Cargo.lock` and its own `target/`.
- It has its own vendored copy of TinyASR at `apps/lite/vendor/tinyasr`, byte-for-byte the same as
  the desktop app's at the time of copying (upstream commit `c2e03f2`), with its own `VENDORED.md`.
  The vendored crate is listed under `exclude` so Cargo does not make it a workspace member.
- The cost is two copies of about 800 KB of upstream source. Accepting that is the point: changing
  one app can never break the other's build. When TinyASR is updated, each copy is updated on its
  own schedule, and each `VENDORED.md` says which commit it holds. The commit must stay at or after
  `ded454f`, the commit that relicensed upstream to Apache-2.0.

## Performance and size budget

These are **targets**, not measurements. M0 turns each into a measured number, and CI then guards it.

| Metric                                  | Target                                   | Basis                                                                                                              |
| --------------------------------------- | ---------------------------------------- | ------------------------------------------------------------------------------------------------------------------ |
| Release binary, stripped, no model      | under 10 MB                              | **6.75 MB measured at M2** (3.5 MB at M0, 4.7 MB at M1); the D-Bus client added about 2 MB; a tray will add more   |
| Model on disk (`hi-mr-ur`)              | about 43 MB unpacked, 31.8 MB downloaded | Measured in the desktop integration                                                                                |
| Resident memory, model loaded           | about 120 MiB                            | Upstream's figure; **119–132 MiB peak measured at M0**                                                             |
| Resident memory, idle, model unloaded   | tens of MB, tray only                    | Estimate                                                                                                           |
| CPU while idle                          | 0%                                       | Design: all threads block on I/O                                                                                   |
| Real-time factor                        | tens of × realtime                       | **0.04–0.05 measured at M0** (about 20–25× realtime), see below                                                    |
| Model load time                         | under 1 s                                | **0.35 s measured at M0**                                                                                          |
| Key down to microphone open             | under 100 ms                             | Target; M1                                                                                                         |
| Key up to inserted text (5 s dictation) | under about 0.5 s                        | **Met in live use (M2):** 5.5–6.8 s dictations recognised in 0.29–0.42 s, inserted about 0.1 s later (about 0.5 s) |

**Units.** Sizes we measured are decimal megabytes (bytes ÷ 1,000,000); upstream quotes mebibytes
(bytes ÷ 1,048,576). The same file is 31.8 MB or 30.4 MiB, so figures from the two sources are not
directly comparable without converting.

**Measured at M0 (2026-12-30).** A 21.4 s Hindi clip, release build, `vanuku-dictate bench`, in a
Fedora 44 container on the development machine (CPU model not recorded, up to 4 threads used):

| Measure              | Result                                                                                                                                                 |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Binary               | 3,482,200 bytes (3.3 MiB) at M0; **4,695,888 bytes (4.5 MiB) at M1** with microphone capture and resampling; stripped, thin LTO, HTTPS client included |
| Model load           | 0.34–0.35 s                                                                                                                                            |
| Decode, 21.4 s audio | 0.86–1.00 s, so a real-time factor of 0.04–0.05                                                                                                        |
| Peak memory          | 119–132 MiB                                                                                                                                            |
| Output               | Identical to the desktop integration for both reference clips (see M0 below)                                                                           |

**Measured at M1 (2026-12-30), on the same machine.** Two clips joined with 1.5 s of silence (33.1 s): load 0.45 s, decode 1.81 s (real-time factor 0.055), peak memory 131.6 MiB. A real-speech clip upsampled to 48 kHz and fed through the resampler gave the same text as the original. The microphone (the default device, which on this machine is PipeWire through ALSA) opened in 45–60 ms, and the first block of audio arrived 22–61 ms after `play()`.

These are single runs on one machine, so treat them as an order of magnitude, not a benchmark. They
need repeating on slower hardware, and the real-time factor includes only the full-context pass. The
binary size will grow as the microphone, input and tray code arrives; the CI ceiling should be set
after M2, not now.

## Size options considered and not adopted

> **DO NOT IMPLEMENT THESE.** Both options below were considered as ways to change the size numbers
> above and **deliberately rejected for now**. They are recorded so that nobody re-derives them and
> builds one by accident.
>
> **If you find either option already implemented** — in the code, the build configuration, the
> release process or the packaging — **stop and ask the project owner whether to roll it back before
> doing anything else.** Do not remove it silently, and do not build further on top of it.

### Option A — Fewer dependencies: download models with the system `curl`

- **What it is:** drop the TLS stack and the HTTP client from the binary, and download model packs by
  running the system's `curl` (or an equivalent) as a subprocess.
- **What it would gain:** roughly a megabyte or two off the binary. This is an estimate; no one has
  measured it.
- **Why it is not adopted:** it adds a **runtime dependency** on a tool the user may not have, or may
  have in an unexpected version, and it moves failure handling out of our process into a subprocess's
  exit code and output. The app is meant to be self-contained: after install, the one thing it needs
  is itself.
- **Not lost:** checksum verification. `curl` can write to standard output, and our process can hash
  that stream as it arrives, so a bad file is still rejected before it is placed. An earlier draft of
  this document claimed otherwise; that was wrong.

### Option B — Single-file install: embed the gzipped model in the binary

- **What it is:** include the compressed language pack in the executable with `include_bytes!`, so
  there is one file of about 38–40 MB and no first-run download.
- **What it would gain:** no network access at all, even once, and a single-file install.
- **Why it is not adopted:** it **forces one language pack on every user**. Someone who needs Tamil
  would receive a Hindi binary, and offering several languages means one build per pack or a binary
  carrying all of them. It also makes the executable roughly ten times larger than the application
  code, which works against the "very lightweight" goal, and it changes how updates and the size gate
  in CI behave.
- **Licensing is not the obstacle:** TinyASR's weights are Apache-2.0, which permits embedding. The
  objection is design, not law.

### How the code keeps these possible

The source layout has the seams (`Fetcher`, `ModelSource`, feature flags) that would let either
option be added without a rewrite, and lists the reserved file names. See
[Seams kept open for the size options](#seams-kept-open-for-the-size-options). The seams are in the
plan; the options are not.

### If the decision is ever reopened

These are not forbidden forever, only not now. Revisit them only with new evidence, for example a
measured size result from the M0 `bench`, or a packaging target (such as an offline installer) that
needs a single file. Record the new decision in the [Decision log](#decision-log) before writing any
code.

## Security and privacy

- **No network after install.** The only outbound request is the model download, to a fixed
  Hugging Face URL at a pinned revision, verified by SHA-256 before use.
- **Audio stays in memory.** It is never written to disk, and not retained after the session ends.
- **No transcript storage** by default. Text is delivered and forgotten, with one narrow exception:
  the most recent dictation is held **in memory only**, for the tray's "Copy last dictation" after a
  failed insertion. It is never written to disk and is dropped on quit. Any future history feature
  must be opt-in and documented.
- **The keyboard listener is the sensitive component** (see [Hotkey capture](#hotkey-capture)). It
  acts on one key and records nothing else.
- **`uinput` access is a privilege.** The grant is to the user account; we document that plainly, as
  the desktop app does.
- **Clipboard writes** briefly expose dictated text to clipboard managers. This is a known cost of
  the paste path and is documented, not hidden.
- **Model files are untrusted input.** TinyASR parses a binary format; a corrupt or hostile file
  could crash the process. Verifying the checksum against the pinned value before loading closes the
  download path, and the config must not allow loading a model from an arbitrary path without saying
  so.

## Risks and open questions

Ordered roughly by how much they could change the plan.

| #   | Risk or question                      | Why it matters                                                                                                                                                                                                    | How we find out                                                                                           |
| --- | ------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------- |
| 1   | **Non-Latin text insertion on Linux** | **GNOME Wayland works end to end** (the daemon inserted Hindi three times in a row in the owner's real use; permission remembered across runs). KDE, X11, other toolkits, terminals and clipboard restore are not | Repeat the spike on KDE and X11; test Qt, browser and terminal; prototype clipboard restore               |
| 2   | **Decode speed on our hardware**      | Decides whether on-release mode feels instant, and so whether live mode is urgent                                                                                                                                 | M0 `bench`                                                                                                |
| 3   | **Windows and macOS hold-to-talk**    | Not implemented anywhere in this repo yet                                                                                                                                                                         | M4, M5 spikes                                                                                             |
| 4   | **Hindi–English code-mixing quality** | Dictation often mixes them; the Hindi pack wrote some English words in Latin script in our test                                                                                                                   | Evaluate with real mixed speech; consider an `en-*` hotkey as a workaround                                |
| 5   | **Incremental `Transcription`**       | Pieces are handed out only once a pause of about 1.5 s has been heard (measured, see M0), so it helps only for dictations with long pauses                                                                        | Plan for the tail latency measured in M0; do not count on early pieces                                    |
| 6   | **No language auto-detect**           | One language per session. `tinylid` could detect it, but only from audio already spoken                                                                                                                           | Decide after M2; a hotkey per language is the simple alternative                                          |
| 7   | **Overlay on GNOME Wayland**          | A non-focusable always-on-top window may not be possible for a plain client                                                                                                                                       | Spike in M3; tray tooltip text is the fallback                                                            |
| 8   | **Upstream stability**                | The project is days old, was GPL until 2026-12-29, and is not yet on crates.io under Apache-2.0                                                                                                                   | Pin the commit; watch the relicense and releases                                                          |
| 9   | **Training-data attribution**         | YODAS v3 is CC BY 3.0                                                                                                                                                                                             | Attribution is carried in the root README's License section                                               |
| 10  | **Microphone start latency**          | Audio is buffered from key down, so only the device's own start-up time can clip speech                                                                                                                           | Measured in M1: 45–60 ms to open, first audio 22–61 ms after play, on one machine. Repeat on others       |
| 11  | **macOS main-thread requirement**     | `enigo` may need the main thread, which conflicts with a separate inserter thread                                                                                                                                 | Check in M5 (unverified, from memory)                                                                     |
| 12  | **Two copies of `tinyasr`**           | Lite and the desktop app each vendor TinyASR, so they can end up on different commits                                                                                                                             | Each `VENDORED.md` records its commit; check both when bumping (see Reuse)                                |
| 13  | **Portal release is not guaranteed**  | On GNOME, releasing a chord's modifiers before its main key sends no `Deactivated`, so recording could not stop                                                                                                   | Watchdog on the repeating `Activated`; prefer a bare-key trigger (untested); keep `evdev` as the fallback |

## Milestones and acceptance

Each milestone is done when its acceptance criteria are demonstrably met, not when the code exists.

### M0 — Foundations

- Cargo project builds on stable with the vendored TinyASR, with no warnings from our own code.
- `models` installs `hi-mr-ur` and `silero_vad`: checksum verified, gunzipped, atomic install, safe to
  interrupt and rerun.
- `transcribe <file>` prints the text for a 16 kHz mono recording.
- `bench` reports load time, real-time factor and peak resident memory.
- Incremental `Transcription` is confirmed or refuted (risk 5): push audio in chunks, check that
  finished pieces come out before `finish()`, and record the latency left after key up.
- Accepted when the output for the two reference clips below matches what was seen in the desktop
  integration, and risk 5 is settled.

**Reference audio.** The clips are not committed. Fetch them from Google's FLEURS dataset, Hindi
(`hi_in`), dev split: the archive is
`https://huggingface.co/datasets/google/fleurs/resolve/main/data/hi_in/audio/dev.tar.gz`, the
transcripts are in `.../data/hi_in/dev.tsv`, and the clips are `10028896103651079035.wav` (10 s) and
`10096022508053277080.wav` (21 s). Only the start of the archive is needed. Check the dataset's
licence before redistributing anything. Convert to 16 kHz mono float before use.

Output seen in the desktop integration with the `hi-mr-ur` pack and language `hi`:

| Clip                   | Text produced                                                                                                                                                   |
| ---------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `10028896103651079035` | वैज्ञानिकों का मानना है कि ओसे लोडस्कंद के द्वारा जानवरों का पीछा करते और खाते हैं, ये सूखते हुए कि वे ज़मीन पर कहाँ रहे होंगे.                                 |
| `10096022508053277080` | Armed versus ने कहा मैंने अपनी बहन और उनके दोस्त को खो दिया और रास्ते में whole chair में दो दिव्यांग लोग थे और लोग उन पर उछल रहे थे और उन्हें धक्का दे रहे थे. |

These are not perfect transcripts. They are the baseline: a later build should produce the same text
or better, and any difference must be understood.

**M0 status (2026-12-30).**

| Criterion                                                                 | State                                                                                                                                                                                                                                                          |
| ------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Builds on stable with the vendored TinyASR, no warnings from our own code | Done. The only warning is upstream's unused `code0` field in the vendored crate. `clippy -D warnings` is clean for our code                                                                                                                                    |
| `models install` is verified, unpacked, atomic and rerunnable             | Done, including a real download from Hugging Face. Unit tests cover a checksum mismatch, an interrupted download, a wrong unpacked size and a rerun. `models verify` (re-checking an installed pack) is not built; an install is recognised by file sizes only |
| `transcribe <file>` prints the text                                       | Done for 16 kHz WAV. Other sample rates are refused with advice until the resampler arrives in M1                                                                                                                                                              |
| `bench` reports load time, real-time factor, peak memory                  | Done; peak memory is Linux only                                                                                                                                                                                                                                |
| Output matches the baseline for both clips                                | Done: identical, word for word                                                                                                                                                                                                                                 |
| Incremental `Transcription` confirmed or refuted (risk 5)                 | **Not settled.** See below                                                                                                                                                                                                                                     |

**Risk 5, settled for now (2026-12-30).** `transcribe --incremental` pushes audio in 20 ms chunks and
reports when pieces appear.

- A single run-on sentence of 21.4 s produced nothing until `finish()`, then the whole text arrived
  0.83 s later.
- Two clips joined by 1.5 s of silence (33.1 s) behaved differently: the first sentence came out
  **while audio was still arriving**, when 13.52 s had been pushed, about 1.8 s after that sentence
  ended. The second sentence (21 s, no pause) came out after the end, 1.29 s later.

So incremental decoding works, but a piece is released only once the decoder has heard a pause of
roughly 1.5 s (upstream documents 1.6 s without its end-of-turn head). For dictation with no long
pauses it changes nothing: the whole decode happens after key up. **Plan with the tail latency
instead:** about 0.04–0.06 s of decoding per second of audio in the unbroken final stretch, so
0.8–1.3 s for 21 s of continuous speech. A 5 s dictation would be about 0.2–0.3 s by the same
ratio, but **that is an extrapolation, not a measurement**. Measuring typical short dictations is
part of M2, and it decides whether the live mode (M3) is worth building.

### M1 — Microphone, on-release

- `record` captures from the default input device, resamples, transcribes on Enter.
- Start-up latency (risk 10) is measured and recorded here.
- Accepted when a spoken Hindi sentence is transcribed correctly from a real microphone on Linux.

**M1 status (2026-12-30).**

| Criterion                                                   | State                                                                                                                                                                                                                                                          |
| ----------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `record` captures, resamples, transcribes                   | Built. The microphone path (device open, capture, cap, stop on Enter or at the limit) ran on real hardware for 2–3 s of **silence**; the output was empty, as expected                                                                                         |
| Microphone opens before the model loads, so nothing is lost | Built: `record` starts capture, then loads the model, which is how the daemon will work after an idle unload                                                                                                                                                   |
| Start-up latency (risk 10)                                  | Measured: 45–60 ms to open, first audio 22–61 ms after `play()`, one machine, default device                                                                                                                                                                   |
| Any WAV sample rate works                                   | Done: resampled with rubato; a 48 kHz upsample of real speech decoded to identical text                                                                                                                                                                        |
| **A spoken Hindi sentence is transcribed correctly**        | **Not verified.** Nobody spoke to the microphone during testing, so the acceptance test has not been run. Try `vanuku-dictate record --save test.wav`, speak a sentence, press Enter, and compare. The saved file lets a failure be replayed with `transcribe` |

### M2 — Linux daemon

**Status (2026-12-30): built for GNOME on Wayland and used for real by the project owner; not
closed.** Acceptance below needs more than one app and session.

Built: hold-to-talk through the GlobalShortcuts portal, on-release decoding, insertion through the
RemoteDesktop and Clipboard portals (Ctrl+V, or Ctrl+Shift+V for terminals), a release watchdog,
short-tap discard, TOML config, `setup`, `doctor`, `insert-test`, notifications, an optional
autostart entry. Audio is captured from key down while the model loads in a worker thread.

Added after the first live test, all **tried by the owner on GNOME Wayland:** a second shortcut
(`terminal_trigger`, Ctrl+Alt+Shift+Space) that pastes with Ctrl+Shift+V; clipboard restore; a
**cancel key** (Ctrl+Alt+Esc) that drops the recording or the dictation still being recognised; and a
**language key** (Ctrl+Alt+L) that cycles Hindi, Marathi, Urdu without reloading the model.

Clipboard restore needed a design change found only by testing. Reading the clipboard when a
dictation starts (`SelectionRead`) returned stale or empty data on GNOME 51. What works: listen for
`SelectionOwnerChanged`, and when someone else copies text, read it **immediately** and keep it in
memory; after a dictation, put that text back (or, if our own text is still on the clipboard, the
text we set). Non-text content and anything marked as a password-manager secret is not kept. Reads
from `wl-copy` returned nothing, which is a quirk of that tool; real application copies work.

**Cancel** is a counter, not an interrupt: pressing it bumps an epoch, and the worker checks the epoch
before decoding and again before inserting. A decode that has already started finishes (under half a
second for a typical dictation) and its result is dropped.

**The tray** is a StatusNotifierItem and a dbusmenu menu written directly on `zbus` (about 400 lines;
`ksni` would have pulled in a second async runtime). It lists the pack's languages as radio items and
Quit, and its icon follows the status (loading, ready, listening, recognising). Plain GNOME has no
tray host, so this was verified against a **stand-in host**: a script that owns
`org.kde.StatusNotifierWatcher`, accepts the registration, reads every icon property and the menu
layout, clicks Marathi (the daemon switched and wrote `state.toml`) and clicks Quit (the daemon exited
cleanly). Nobody has seen the icon drawn. The daemon registers again whenever the watcher appears,
so enabling the AppIndicator extension later shows it.

**One loop for every platform.** `daemon.rs` takes a `platform::Session` (an event channel, an
`Inserter`, a `Ui`) and knows nothing of D-Bus or Win32. A platform reports shortcuts, tray clicks and
Quit as `Event`s on one channel.

Not built: first-run download from a tray (`setup` does it from the terminal), "Copy last dictation",
the `evdev` and `uinput` fallbacks.

What was shown live, on one machine (GNOME Shell 51.2, Wayland): `doctor` all green; three
dictations of 5.5–6.8 s were each recognised in 0.29–0.42 s and inserted about 0.1 s later, and the
text was correct; with the permissions saved, the daemon was ready 0.42 s after start. **Not
verified live:** the release watchdog and short-tap discard (unit-tested only), the tray on a real
desktop, Qt,
browsers, Electron, KDE, X11, a bare-key trigger such as F9, permissions across a reboot, Marathi
and Urdu.

- Accepted when Hindi text is inserted into a GTK app, a Qt app, a browser text field and a terminal
  on at least one Wayland session and one X11 session, with no permission prompt after the one-time
  setup, and a failure always leaves the text on the clipboard with a visible notice.
- The insertion spike (risk 1) is finished for KDE and X11 as well as GNOME (GNOME is done).

### M3 — Live mode

- `Session`-based streaming, per-commit insertion, optional overlay or tray text.
- The detailed, phased plan, with the measurements, is in [Live-mode-plan.md](Live-mode-plan.md).
  **Built 2026-12-31 behind `decoding = "live"` (default off): unit-tested and measured on one clip,
  never tried on a desktop.** The partial-text display is the Linux tray tooltip only.
- Accepted when live text is inserted in order, never duplicated or lost across pauses, and
  cancelling mid-sentence inserts nothing further.
- If M0 shows incremental on-release decoding is fast enough, this milestone shrinks to the overlay
  and may be dropped or postponed.

### M4 — Windows

**Status (2026-12-30): written and compiling; never run.** `cargo check` and `clippy` pass for
`x86_64-pc-windows-gnu` and the crate links into a 4.9 MB `.exe`, but there was no Windows machine.
Unit-tested on Linux: shortcut parsing, the key-chord tracker (hold, repeat, modifier-first release,
exact-modifier matching, cancel while talking), and conversion of text into UTF-16 keystrokes.
**Unverified:** the keyboard hook, `SendInput` typing, the tray window and menu, balloons, registry
autostart, console handling, and microphone capture through WASAPI.

Design: a `WH_KEYBOARD_LL` hook (not `RegisterHotKey`, which never reports a release), so no
watchdog; the main key is swallowed while the chord is down; text is typed as `KEYEVENTF_UNICODE`
keystrokes in batches, after waiting up to 1.5 s for the modifiers to be released, so the clipboard
is untouched and `paste` and `restore_clipboard` do not apply; typing into an administrator window
fails unless Vanuku Dictate is also elevated; `tray = false` on Windows also silences balloons.

- Low-level hook for hold-to-talk, Unicode typing, tray.
- Accepted on Windows 11 with Hindi text typed into Notepad, a browser and a terminal.

### M5 — macOS

**Status: written 2026-12-31, compiles with stand-ins, never run.** The macOS SDK is not available on
the development machine, so `src/macos/` was checked for `aarch64-apple-darwin` and
`x86_64-apple-darwin` with the microphone (`cpal`) and download (`ureq`) layers replaced by stubs; those
two files and the link step are unchecked. The pure logic (key-code mapping, Unicode chunking) is in
`macos_pure` and is unit-tested on every platform.

- Hotkeys: a `CGEventTap`, active when Accessibility is granted (it can swallow the shortcut key),
  listen-only otherwise (Input Monitoring). Events feed the same `ChordTracker` as Windows.
- Typing: `CGEventKeyboardSetUnicodeString` in pieces of at most 16 UTF-16 units that never split a
  surrogate pair; the clipboard is not used.
- Menu-bar item (`NSStatusItem`, `objc2`) on the main thread with the daemon on a worker thread;
  notifications through `osascript`; autostart through a LaunchAgent; `packaging/macos/build-app.sh`
  builds an ad-hoc-signed `.app`.
- Accepted on a current macOS with the permission prompts handled clearly when denied. **Not met:
  nobody has run it.** Open questions: which of Accessibility and Input Monitoring each tap mode needs,
  whether the tap overrides Ctrl+Option+Space (macOS's own input-source shortcut), and how the app
  behaves when launched from the bundle with no arguments.

### M6 — Release

- CI builds and tests on Linux, Windows and macOS (the Windows and macOS jobs have never run).
- A size gate fails the build if the stripped binary exceeds the agreed ceiling. **Not built.**
- Prebuilt binaries and Linux packages. **Built locally 2026-12-31** in `packaging/linux/`: a tarball with
  `install.sh`, `.deb`, `.rpm`, AppImage and Flatpak, built on Ubuntu 22.04 (glibc 2.34 or newer).
  The tarball, `.deb` and `.rpm` were installed and removed in Debian 12 and Fedora 44 containers; the
  AppImage ran through `--appimage-extract-and-run`; the Flatpak was built and run for `--version` and
  `doctor` only. None has run on a desktop, and `.github/workflows/release.yml` (tag `v*`, draft
  release with `SHA256SUMS`) has never run on GitHub. Inside a Flatpak the app skips
  `Registry.Register` and asks the Background portal for start at login; under an AppImage the desktop
  entry points at the `.AppImage` file.
- The release ships a notice file with the TinyASR, Silero VAD and training-data attributions (the repository's own are in the root README's License section).

## Decision log

Decisions made so far, so they are not relitigated without new information.

| Date       | Decision                                                                                                                      | Reason                                                                                                                                                                                                                                                                                                                                                     |
| ---------- | ----------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 2026-12-30 | TinyASR is the only engine                                                                                                    | Defines the project; keeps it small                                                                                                                                                                                                                                                                                                                        |
| 2026-12-30 | Vendor `tinyasr`, pinned at or after upstream `ded454f`                                                                       | crates.io `0.1.0` is GPL; a git dependency would clone about 2 GB                                                                                                                                                                                                                                                                                          |
| 2026-12-30 | Single binary, no webview, no async runtime                                                                                   | The "lightweight" goal                                                                                                                                                                                                                                                                                                                                     |
| 2026-12-30 | On-release decoding first, live second                                                                                        | Simpler, more accurate, and avoids the per-commit clipboard race                                                                                                                                                                                                                                                                                           |
| 2026-12-30 | Linux first                                                                                                                   | It is where the project is developed and tested                                                                                                                                                                                                                                                                                                            |
| 2026-12-30 | Copy and adapt desktop modules rather than extract a shared crate now                                                         | Do not destabilise a working app or delay M0                                                                                                                                                                                                                                                                                                               |
| 2026-12-30 | Open the microphone only while the key is held                                                                                | Privacy: the OS indicator matches real use                                                                                                                                                                                                                                                                                                                 |
| 2026-12-30 | **Do not** download models with system `curl`; keep TLS in the binary                                                         | A runtime dependency and less predictable behaviour across machines; verification is unaffected; see [Size options](#size-options-considered-and-not-adopted)                                                                                                                                                                                              |
| 2026-12-30 | **Do not** embed the model in the binary                                                                                      | Forces one language on everyone; see [Size options](#size-options-considered-and-not-adopted)                                                                                                                                                                                                                                                              |
| 2026-12-30 | Put model fetching and model sourcing behind traits; reserve, but do not create, the option files and features                | Leaves A and B cheap to add later without implementing them now                                                                                                                                                                                                                                                                                            |
| 2026-12-30 | Open the mic immediately on key down and buffer audio while the model loads                                                   | Otherwise the start of speech is lost after an idle unload                                                                                                                                                                                                                                                                                                 |
| 2026-12-30 | Cancel by short-tap discard, an optional `cancel_key` (default none), and a tray item; not `Esc`                              | A listener cannot swallow keys, so `Esc` would reach the focused app (provisional)                                                                                                                                                                                                                                                                         |
| 2026-12-30 | Insertion is asynchronous and is not a state of the dictation machine                                                         | A key press during a paste must not be dropped                                                                                                                                                                                                                                                                                                             |
| 2026-12-30 | The clipboard is never written when it holds data we cannot restore; keep the last dictation in memory only                   | Resolves the "do not touch" versus "copy instead" contradiction without storing transcripts                                                                                                                                                                                                                                                                |
| 2026-12-30 | First run is driven from the tray, with consent before the download                                                           | A tray app has no terminal; the download is the only network request                                                                                                                                                                                                                                                                                       |
| 2026-12-30 | Tray choices go in a separate `state.toml`, not `config.toml`                                                                 | Never rewrite a file the user hand-edited                                                                                                                                                                                                                                                                                                                  |
| 2026-12-30 | `daemon.rs` is platform-neutral; a platform supplies a `Session` of events, an `Inserter` and a `Ui`                          | Cancel, language switching and the tray are written once. Windows was added without touching the Linux code                                                                                                                                                                                                                                                |
| 2026-12-30 | The tray is hand-written on `zbus`, not `ksni`                                                                                | `ksni` needs a second async runtime (tokio) beside `zbus`'s `async-io`; the protocol is two small interfaces                                                                                                                                                                                                                                               |
| 2026-12-30 | Cancel drops the result instead of interrupting the decode                                                                    | A decode is under half a second; interrupting TinyASR mid-job would need changes to the vendored crate                                                                                                                                                                                                                                                     |
| 2026-12-30 | Clipboard restore reads when others copy, not when we paste                                                                   | `SelectionRead` at paste time was stale or empty on GNOME 51; reading at the `SelectionOwnerChanged` signal worked                                                                                                                                                                                                                                         |
| 2026-12-30 | Windows uses a keyboard hook and typed Unicode, not `RegisterHotKey` and the clipboard                                        | The hook reports releases, so no watchdog; typing leaves the clipboard alone. Never run on Windows                                                                                                                                                                                                                                                         |
| 2026-12-30 | ~~macOS is not written until it can be compiled~~ **Superseded 2026-12-31**                                                   | Unbuildable, unrunnable code from this machine would be a liability                                                                                                                                                                                                                                                                                        |
| 2026-12-31 | macOS is written, but labelled never run, and checked with stubs for the parts that need the SDK                              | The owner asked for it; the labelling is what keeps it honest                                                                                                                                                                                                                                                                                              |
| 2026-12-31 | All 38 upstream packs are in the catalog; `--pack` picks one; one pack is loaded at a time                                    | Each is pinned to the upstream revision with its published size and SHA-256; reloading to switch packs costs about 0.4 s                                                                                                                                                                                                                                   |
| 2026-12-31 | Ship tarball, `.deb`, `.rpm`, AppImage and Flatpak, built on Ubuntu 22.04                                                     | An old glibc runs on newer systems; the model is downloaded, not shipped                                                                                                                                                                                                                                                                                   |
| 2026-12-31 | Live mode is opt-in (`decoding = "live"`); on-release stays the default                                                       | It costs about seven times the CPU while speaking and the first design (typing each sentence while speaking) did not work; the text matched on-release on the clips measured                                                                                                                                                                               |
| 2026-12-31 | Live mode recognises while the key is held but inserts everything after the release                                           | Typing while the shortcut's modifiers are held makes the desktop see them released and ends the hold mid-sentence (found in the first desktop test)                                                                                                                                                                                                        |
| 2026-12-31 | The tray menu replies with `(ia{sv}av)` nodes; the first version sent `(ivav)`                                                | Found by recording the D-Bus traffic on the owner's GNOME 51: wrapping the properties in a variant made the AppIndicator extension read every item without properties, so labels and radio dots froze at the first draw (the daemon was in Live, the menu showed Standard). Fixed and covered by a unit test; the fix has not yet been seen on the desktop |
| 2026-12-31 | Shortcuts are edited through the portal's `ConfigureShortcuts`, from a tray item; no editor of our own                        | The desktop owns the shortcuts and remembers them, so an app-side editor would fight it. Whether GNOME's backend implements the call is untested; on an error the daemon points to Settings, Keyboard, Shortcuts                                                                                                                                           |
| 2026-12-31 | The tray menu has Language and Mode drop-downs instead of a flat list, with theme icons                                       | The owner asked for a smaller, icon-led menu. The AppIndicator extension draws only labels, icons, ticks and submenus, so buttons or arrows inside a row are not possible; icons sit at the right end of a row and not on submenu rows. Unit-tested; not yet seen on the desktop                                                                           |
| 2026-12-31 | `AboutToShow` answers `false`, so the host never refetches the menu as a drop-down opens                                      | Found from the extension's source after the owner reported drop-downs closing as they opened: any refetch re-applies `children-display`, which replaces (destroys and recreates) the row. The extension refetches on its own after `LayoutUpdated`. Reasoned from the code and unit-tested; not yet confirmed on the desktop                               |
| 2026-12-30 | Launch-at-login is out of M2                                                                                                  | Separate per-platform work; tracked as I-13                                                                                                                                                                                                                                                                                                                |
| 2026-12-30 | ~~One shared `vendor/tinyasr` at the repo root~~ **Superseded the same day**                                                  | The owner asked for Vanuku Dictate to be independent of the other apps                                                                                                                                                                                                                                                                                     |
| 2026-12-30 | Vanuku Dictate is its own Cargo workspace with its own vendored `tinyasr`; no dependency outside `apps/lite`                  | Changing one app can never break the other; the cost is a second copy of about 800 KB                                                                                                                                                                                                                                                                      |
| 2026-12-30 | Linux insertion goes through the RemoteDesktop and Clipboard portals, with the restore token stored; `uinput` is the fallback | Spike on GNOME: portal clipboard plus Ctrl+V passed 4 of 4 for Hindi, Marathi, Urdu and mixed text, and the permission was remembered. Reverses the desktop app's earlier removal of the portal, whose cause (no stored token) does not apply here                                                                                                         |
| 2026-12-30 | Linux hotkey: GlobalShortcuts portal first, `evdev` as the fallback                                                           | Spike on GNOME: press and release arrive within a few ms and no device grant is needed; but the release signal is not guaranteed, so a watchdog is required (provisional)                                                                                                                                                                                  |
| 2026-12-30 | Do not type non-Latin text as portal keysyms                                                                                  | Dropped silently by GNOME in the spike, and slow                                                                                                                                                                                                                                                                                                           |
| 2026-12-30 | `rubato` 5, not 0.16; resample whole recordings with the FFT resampler                                                        | The crate is independent of the desktop pin; a fixed ratio and on-release decoding need no streaming resampler yet                                                                                                                                                                                                                                         |
| 2026-12-30 | Cap a recording (120 s by default) and count what was dropped                                                                 | A forgotten stream must not grow memory without bound                                                                                                                                                                                                                                                                                                      |
| 2026-12-30 | `ureq` on rustls with the `ring` provider, not `aws-lc-rs`                                                                    | No cmake or extra C build, smaller binary. Post-quantum key exchange does not matter: files are public and checked against a pinned SHA-256                                                                                                                                                                                                                |
| 2026-12-30 | On-release mode decodes incrementally during recording, insert once at key up                                                 | Hides decode latency only across pauses of about 1.5 s or more; **measured in M0, see risk 5**                                                                                                                                                                                                                                                             |
| 2026-12-30 | Do not load the paragraph model                                                                                               | Keeps committed text append-only                                                                                                                                                                                                                                                                                                                           |
| 2026-12-30 | The Linux daemon decodes the whole recording at key up, not incrementally                                                     | Simplest thing that met the target: 5.5–6.8 s of speech was recognised in 0.29–0.42 s in live use. Incremental decoding stays a later option (risk 5)                                                                                                                                                                                                      |
| 2026-12-30 | `zbus` 5 with `blocking-api`, not zbus 6                                                                                      | zbus 6 removed the blocking module; threads and channels are used throughout, so no async runtime is needed                                                                                                                                                                                                                                                |
| 2026-12-30 | The daemon registers as `com.vanuku.Dictate` and `setup` installs a matching `.desktop` entry                                 | The portals refuse an unidentified host app ("App info not found"); found in the hotkey spike                                                                                                                                                                                                                                                              |
| 2026-12-30 | A watchdog ends a hold when key repeat stops                                                                                  | GNOME sends no `Deactivated` if the modifiers are released first; the silence limit is the key-repeat delay plus 250 ms. Unit-tested only so far                                                                                                                                                                                                           |
| 2026-12-30 | The recognised text is logged only at debug level                                                                             | Dictation is private; the info log shows a character count                                                                                                                                                                                                                                                                                                 |
| 2026-12-31 | The product is named **Vanuku Dictate**; the old name is gone from the tree                                                   | The owner chose it. Command and crate `vanuku-dictate`, app id `com.vanuku.Dictate`, variables `VANUKU_DICTATE_DATA`, `_CONFIG` and `_LOG`. Data and config of the old name are not migrated by code; move the folders by hand                                                                                                                             |
