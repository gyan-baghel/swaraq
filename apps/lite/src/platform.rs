//! What the daemon needs from an operating system, as small traits, so the dictation logic in
//! `daemon.rs` is written once and each platform only supplies hotkeys, insertion and a status icon.
//!
//! A platform starts its own threads and reports everything that happens as [`Event`]s on one
//! channel, so the daemon is a single loop with no knowledge of D-Bus, Win32 or anything else.

use crate::config::{Decoding, PasteKey};
use crate::error::Result;
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

/// The shortcuts the user can bind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Hotkey {
    /// Hold to dictate; pastes with the configured key.
    Talk,
    /// Hold to dictate into a terminal; pastes with Ctrl+Shift+V.
    TalkTerminal,
    /// Throw away what is being recorded or recognised.
    Cancel,
    /// Switch to the next language of the pack.
    NextLanguage,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyEvent {
    Activated(Instant),
    Deactivated(Instant),
}

/// Everything a platform can tell the daemon.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Key(Hotkey, KeyEvent),
    /// The user picked a language from the tray menu.
    SetLanguage(String),
    /// The user chose when text is inserted from the tray menu.
    SetDecoding(Decoding),
    /// The user asked the tray menu to change the shortcuts.
    EditShortcuts,
    /// The user chose Quit from the tray menu, or the session is ending.
    Quit,
}

/// What the status icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// The model is loading.
    Loading,
    /// Waiting for the shortcut.
    Idle,
    /// Recording.
    Listening,
    /// Recognising and pasting.
    Working,
}

/// Several pieces of text inserted as one operation: a live dictation. The platform may hold
/// something for the whole operation (the clipboard) and gives it back in [`InsertStream::finish`].
pub trait InsertStream {
    /// Insert the next piece, after the ones before it.
    fn push(&mut self, text: &str) -> Result<()>;
    /// Nothing more is coming. Always called, including after a cancel.
    fn finish(self: Box<Self>);
}

/// Puts text into the focused application.
pub trait Inserter: Send + Sync {
    /// Paste `text`. With `restore`, give the clipboard back its previous text afterwards, on
    /// platforms where insertion goes through the clipboard.
    fn paste(&self, text: &str, delay: Duration, key: PasteKey, restore: bool) -> Result<()>;

    /// Start a live insertion. With `restore`, the clipboard's previous text is read once now and
    /// given back once at [`InsertStream::finish`], on platforms where insertion uses the clipboard.
    fn begin<'a>(
        &'a self,
        delay: Duration,
        key: PasteKey,
        restore: bool,
    ) -> Result<Box<dyn InsertStream + 'a>>;
}

/// An [`InsertStream`] for platforms that type text directly and so hold nothing between pieces:
/// every piece is a plain [`Inserter::paste`].
pub struct PasteEach<'a> {
    inserter: &'a dyn Inserter,
    delay: Duration,
    key: PasteKey,
}

impl<'a> PasteEach<'a> {
    pub fn new(inserter: &'a dyn Inserter, delay: Duration, key: PasteKey) -> Self {
        Self {
            inserter,
            delay,
            key,
        }
    }
}

impl InsertStream for PasteEach<'_> {
    fn push(&mut self, text: &str) -> Result<()> {
        self.inserter.paste(text, self.delay, self.key, false)
    }

    fn finish(self: Box<Self>) {}
}

/// Messages and the status icon. Every method must be cheap and must never fail loudly: a missing
/// notification daemon or tray must not stop dictation.
pub trait Ui: Send + Sync {
    fn notify(&self, summary: &str, body: &str);
    fn set_status(&self, status: Status);
    /// The language now in use, as a code from the pack (`hi`, `mr`, `ur`).
    fn set_language(&self, code: &str);
    /// The provisional text of a live dictation, replacing the last one. An empty string clears
    /// it. Platforms with nowhere to show it ignore it.
    fn set_partial(&self, _text: &str) {}
    /// When text is inserted now, so a menu can show it. Platforms without such a menu ignore it.
    fn set_decoding(&self, _decoding: Decoding) {}
    /// Open the platform's own editor for the shortcuts. Platforms without one say so, and the
    /// daemon points the user at the settings file.
    fn edit_shortcuts(&self) -> Result<()> {
        Err(crate::error::Error::Other(
            "this platform has no shortcut editor".into(),
        ))
    }
}

/// A running platform: its events, and the two things it can do for the daemon.
pub struct Session {
    pub events: Receiver<Event>,
    pub inserter: Arc<dyn Inserter>,
    pub ui: Arc<dyn Ui>,
    /// How long without a key-repeat counts as the key having been released, for platforms that
    /// can lose the release signal (GNOME). `None` when the platform reports releases reliably.
    pub release_silence: Option<Duration>,
    /// What each bound shortcut is now, to show the user.
    pub triggers: Vec<(Hotkey, String)>,
}

impl Session {
    pub fn trigger(&self, hotkey: Hotkey) -> &str {
        self.triggers
            .iter()
            .find(|(h, _)| *h == hotkey)
            .map_or("", |(_, t)| t.as_str())
    }
}
