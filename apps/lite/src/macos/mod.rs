//! macOS: an event tap for the hold-to-talk shortcuts, text typed with synthetic key events, and a
//! status-bar icon. Everything is plain Core Graphics, Core Foundation and AppKit through the
//! `core-graphics`, `core-foundation` and `objc2` crates; no Objective-C compiler and no runtime.
//!
//! Why these choices (docs/Architecture.md, "macOS"):
//!
//! * **Event tap, not Carbon hot keys.** `RegisterEventHotKey` reports a press but not the release,
//!   and hold-to-talk needs the release. A `CGEventTap` sees key down, key up and modifier changes.
//!   An *active* tap can also drop the shortcut's key so the application never sees it; that needs
//!   the Accessibility permission. Without it the tap falls back to *listen-only* (Input Monitoring
//!   permission), which cannot drop the key, so a held `Space` may type spaces. `release_silence` is
//!   `None`: a tap reports every release.
//! * **Typing, not the clipboard.** `CGEventKeyboardSetUnicodeString` types any Unicode text on a
//!   synthetic key event whatever the keyboard layout, and leaves the clipboard alone, so there is
//!   nothing to restore and no paste key to choose (`paste` and `restore_clipboard` are ignored).
//! * **AppKit owns the main thread.** The status item needs it, so the dictation daemon runs on a
//!   worker thread and the main thread runs the AppKit event loop (see `commands::run`).
//!
//! Three permissions are involved, each asked for by macOS the first time it is needed and granted
//! in System Settings > Privacy & Security: Accessibility (typing, and dropping the shortcut key),
//! Input Monitoring (seeing the keys) and Microphone.
//!
//! **This code has never been run on a Mac.** It was written on Linux and compile-checked there
//! for `aarch64-apple-darwin` and `x86_64-apple-darwin` with the microphone and download layers
//! replaced by stubs (the real ones need the macOS SDK). The pure parts (key-code mapping, chord
//! tracking, text pieces, the login item and notification text) are unit-tested in `pure.rs`; the
//! system calls are not.

pub mod autostart;
pub mod commands;
pub mod hotkey;
pub mod insert;
pub mod notify;
pub mod permissions;
pub mod tray;

use crate::asr::catalog::Pack;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::platform::{Event, Hotkey, Session, Ui};
use crate::triggers::Trigger;
use std::sync::Arc;
use std::sync::mpsc;

/// The identifier of the login item and of the app bundle.
pub const APP_ID: &str = "com.vanuku.swaraq.Lite";

/// Whether this program was started from inside an app bundle (`Swaraq Lite.app/Contents/MacOS/`),
/// which is how a double click or the login item starts it: with no arguments, meaning `run`.
pub fn in_app_bundle() -> bool {
    std::env::current_exe().is_ok_and(|exe| {
        let in_macos_dir = exe
            .parent()
            .and_then(|dir| dir.file_name())
            .is_some_and(|name| name == "MacOS");
        in_macos_dir
            && exe
                .ancestors()
                .any(|path| path.extension().is_some_and(|e| e == "app"))
    })
}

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

/// Messages and the status icon: a notification through `osascript`, and, when the tray is on, the
/// status item (updated on the main thread).
struct MacUi {
    tray: bool,
}

impl Ui for MacUi {
    fn notify(&self, summary: &str, body: &str) {
        log::info!("{summary}: {body}");
        notify::show(summary, body);
    }

    fn set_status(&self, status: crate::platform::Status) {
        if self.tray {
            tray::set_status(status);
        }
    }

    fn set_language(&self, code: &str) {
        if self.tray {
            tray::set_language(code);
        }
    }
}

/// Install the event tap and prepare the tray. The returned [`tray::Tray`] (present when the tray is
/// on) must be run on the main thread, which is what keeps the status item alive.
pub fn prepare(
    config: &Config,
    pack: &Pack,
    language: &str,
) -> Result<(Session, Option<tray::Tray>)> {
    let (tx, rx) = mpsc::channel::<Event>();
    let list = bindings(config)?;
    let mode = hotkey::install(list.clone(), tx.clone())?;
    match mode {
        hotkey::Mode::Active => {
            log::info!("event tap: active (the shortcut keys are not passed on)")
        }
        hotkey::Mode::ListenOnly => log::warn!(
            "event tap: listen-only, because Accessibility is not granted; the shortcut keys are \
             also delivered to the focused application"
        ),
    }
    let tray = config
        .tray
        .then(|| tray::Tray::new(pack.languages.to_vec(), language, tx));
    let session = Session {
        events: rx,
        inserter: Arc::new(insert::CgInserter),
        ui: Arc::new(MacUi {
            tray: tray.is_some(),
        }),
        release_silence: None,
        triggers: list.iter().map(|(h, t)| (*h, t.describe())).collect(),
    };
    Ok((session, tray))
}
