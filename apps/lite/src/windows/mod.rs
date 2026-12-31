//! Windows: a low-level keyboard hook for the hold-to-talk shortcuts, text typed with `SendInput`,
//! and a tray icon. Everything is plain Win32 through `windows-sys`; no extra runtime.
//!
//! Why these choices (docs/Architecture.md, "Windows"):
//!
//! * **Hook, not `RegisterHotKey`.** `RegisterHotKey` reports a press but never a release, and
//!   hold-to-talk needs the release. A `WH_KEYBOARD_LL` hook sees both, and unlike on GNOME the
//!   release is always reported, so no watchdog is needed (`release_silence` is `None`).
//! * **Typing, not the clipboard.** `SendInput` with `KEYEVENTF_UNICODE` types any Unicode text in
//!   one call, independent of the keyboard layout, and leaves the clipboard alone, so there is
//!   nothing to restore and no paste key to choose (`paste` and `restore_clipboard` are ignored).
//! * **No permission dialog.** Windows asks for nothing, with one exception: a window running as
//!   administrator ignores keystrokes from a normal process, so dictation into it needs Vanuku Dictate
//!   to run as administrator too.
//!
//! **This code compiles for Windows but has never been run:** it was written and compile-checked
//! on Linux. The pure parts (shortcut parsing, chord tracking, typing strokes) are unit-tested in
//! `triggers.rs`; the Win32 calls themselves are not.

pub mod autostart;
pub mod commands;
pub mod hotkey;
pub mod insert;
pub mod tray;

use crate::asr::catalog::Pack;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::platform::{Event, Hotkey, Session, Ui};
use crate::triggers::Trigger;
use std::sync::Arc;
use std::sync::mpsc;

/// The shortcuts to install, parsed from the settings. A shortcut whose setting is empty is off.
pub fn bindings(config: &Config) -> Result<Vec<(Hotkey, Trigger)>> {
    let all = [
        (Hotkey::Talk, "trigger", &config.trigger),
        (
            Hotkey::TalkTerminal,
            "terminal_trigger",
            &config.terminal_trigger,
        ),
        (Hotkey::Cancel, "cancel_trigger", &config.cancel_trigger),
        (
            Hotkey::NextLanguage,
            "language_trigger",
            &config.language_trigger,
        ),
    ];
    let mut list = Vec::new();
    for (hotkey, name, text) in all {
        if text.trim().is_empty() {
            continue;
        }
        let trigger = Trigger::parse(text).map_err(|e| Error::Config(format!("`{name}`: {e}")))?;
        list.push((hotkey, trigger));
    }
    Ok(list)
}

/// Install the keyboard hook and the tray icon, and return what the daemon loop needs.
pub fn start(config: &Config, pack: &Pack, language: &str) -> Result<Session> {
    let (tx, rx) = mpsc::channel::<Event>();
    let list = bindings(config)?;
    hotkey::install(list.clone(), tx.clone())?;
    let ui: Arc<dyn Ui> = if config.tray {
        tray::start(pack.languages.to_vec(), language, tx)
    } else {
        Arc::new(tray::LogOnly)
    };
    Ok(Session {
        events: rx,
        inserter: Arc::new(insert::SendInputInserter),
        ui,
        release_silence: None,
        triggers: list.iter().map(|(h, t)| (*h, t.describe())).collect(),
    })
}
