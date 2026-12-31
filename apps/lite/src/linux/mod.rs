//! Linux: everything that talks to the desktop through its portals (hotkey, input, clipboard,
//! notifications) and the files a desktop app leaves behind (desktop entry, autostart).
//!
//! Why portals and not `/dev/input` and `/dev/uinput`: they need no root grant, work on Wayland, and
//! the permission is asked once and remembered. The reasoning and the measurements are in
//! docs/Architecture.md ("Spike results").

pub mod desktop;
pub mod notify;
pub mod portal;
pub mod settings;
pub mod shortcuts;
pub mod tray;
pub mod typist;

/// The application id. The desktop looks for `<id>.desktop` to identify us, so the two must match.
pub const APP_ID: &str = "com.vanuku.swaraq.Lite";

use crate::asr::catalog::Pack;
use crate::config::Config;
use crate::error::Result;
use crate::platform::{Event, Hotkey, Session, Status, Ui};
use shortcuts::Binding;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use typist::Typist;
use zbus::blocking::Connection;

/// The shortcuts to ask the desktop for. A shortcut whose setting is empty is not asked for.
pub fn bindings(config: &Config) -> Vec<Binding<'_>> {
    let mut list = vec![Binding {
        hotkey: Hotkey::Talk,
        description: "Hold to dictate",
        suggestion: &config.trigger,
    }];
    let optional = [
        (
            Hotkey::TalkTerminal,
            "Hold to dictate into a terminal",
            &config.terminal_trigger,
        ),
        (
            Hotkey::Cancel,
            "Cancel the dictation in progress",
            &config.cancel_trigger,
        ),
        (
            Hotkey::NextLanguage,
            "Switch to the next language",
            &config.language_trigger,
        ),
    ];
    for (hotkey, description, suggestion) in optional {
        if !suggestion.trim().is_empty() {
            list.push(Binding {
                hotkey,
                description,
                suggestion,
            });
        }
    }
    list
}

/// The desktop's side of the daemon: notifications and the status icon.
struct DesktopUi {
    conn: Connection,
    tray: Option<tray::Tray>,
    /// The shortcut session, to open the desktop's shortcut editor.
    shortcuts: zbus::zvariant::OwnedObjectPath,
}

impl Ui for DesktopUi {
    fn notify(&self, summary: &str, body: &str) {
        notify::show(&self.conn, summary, body);
    }

    fn set_status(&self, status: Status) {
        if let Some(tray) = &self.tray {
            tray.set_status(status);
        }
    }

    fn set_language(&self, code: &str) {
        if let Some(tray) = &self.tray {
            tray.set_language(code);
        }
    }

    fn set_decoding(&self, decoding: crate::config::Decoding) {
        if let Some(tray) = &self.tray {
            tray.set_decoding(decoding);
        }
    }

    fn edit_shortcuts(&self) -> Result<()> {
        shortcuts::configure(&self.conn, &self.shortcuts)
    }

    fn set_partial(&self, text: &str) {
        // Provisional text is private: the default log never holds it.
        log::debug!("partial: {text}");
        if let Some(tray) = &self.tray {
            tray.set_partial(text);
        }
    }
}

/// Connect to the desktop: bind the shortcuts, get permission to paste, publish the tray icon.
/// The first time, the desktop shows approval dialogs, so this can take as long as the user does.
pub fn start(
    config: &Config,
    pack: &Pack,
    language: &str,
    dialog_wait: Duration,
) -> Result<Session> {
    let conn = portal::connect(APP_ID)?;
    let (tx, rx) = mpsc::channel::<Event>();
    let (granted, shortcut_session) =
        shortcuts::bind(&conn, &bindings(config), dialog_wait, tx.clone())?;
    let typist = Typist::open(&conn, &typist::token_file()?, dialog_wait)?;

    let tray = config
        .tray
        .then(|| tray::Tray::start(pack.languages.to_vec(), language, tx))
        .flatten();

    let repeat = settings::key_repeat();
    let release_silence = settings::release_silence(repeat);
    log::debug!("key repeat: {repeat:?}, release silence: {release_silence:?}");
    let mut triggers: Vec<(Hotkey, String)> = granted.into_iter().collect();
    triggers.sort_by_key(|(h, _)| *h as u8);
    Ok(Session {
        events: rx,
        inserter: Arc::new(typist),
        ui: Arc::new(DesktopUi {
            conn,
            tray,
            shortcuts: shortcut_session,
        }),
        release_silence,
        triggers,
    })
}
