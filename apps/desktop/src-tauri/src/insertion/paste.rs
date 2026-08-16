//! Delivery mechanics shared by the platform backends.
//!
//! Windows and macOS both reach the focused window by synthesising input with
//! enigo, so that work is common to them and lives here.
//!
//! **Linux is not part of it.** It types through `/dev/uinput` instead (see
//! [`super::uinput`]), which needs no enigo and — deliberately — no XDG portal.
//! Only [`copy_only`] is shared with Linux, as the fallback for text that
//! cannot be expressed as keystrokes.

use async_trait::async_trait;

use super::{Capabilities, InsertError, InsertMethod, TextInsertionBackend};

// enigo is a Windows/macOS-only dependency now; referencing it on Linux
// would fail to compile, since it is absent from that target table.
#[cfg(not(target_os = "linux"))]
mod synthetic {
    use super::{InsertError, InsertMethod};
    use std::sync::{Mutex, OnceLock};
    use std::time::Duration;

    use enigo::{Direction, Enigo, Key, Keyboard, Settings};

    use super::{Capabilities, InsertError, InsertMethod, TextInsertionBackend};
    use async_trait::async_trait;

    /// How long to leave the transcript on the clipboard before restoring the
    /// user's previous contents. Pasting is asynchronous from our point of view —
    /// the target application reads the clipboard when it processes the keystroke,
    /// so restoring immediately races it and pastes the wrong thing.
    const CLIPBOARD_SETTLE: Duration = Duration::from_millis(350);

    /// The paste chord: Cmd+V on macOS, Ctrl+V everywhere else.
    pub(super) fn paste_modifier() -> Key {
        if cfg!(target_os = "macos") {
            Key::Meta
        } else {
            Key::Control
        }
    }

    /// The live input connection, created once and reused.
    ///
    /// Constructing an `Enigo` costs 4–10 s on GNOME Wayland — the RemoteDesktop
    /// portal handshake and libei device negotiation — measured on this machine
    /// with `examples/inject_probe`. Building one per insertion would put that
    /// delay in front of every dictated sentence, so the connection is held open
    /// for the life of the process.
    static INPUT: OnceLock<Mutex<Option<Enigo>>> = OnceLock::new();

    fn slot() -> &'static Mutex<Option<Enigo>> {
        INPUT.get_or_init(|| Mutex::new(None))
    }

    /// Run `f` against the shared input connection, opening it on first use.
    fn with_input<T>(
        f: impl FnOnce(&mut Enigo) -> Result<T, InsertError>,
    ) -> Result<T, InsertError> {
        let mut guard = slot()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());

        if guard.is_none() {
            *guard = Some(Enigo::new(&Settings::default()).map_err(|e| {
                // On macOS this is overwhelmingly "Accessibility permission not
                // granted"; on Wayland it is a denied or unavailable portal.
                InsertError::PermissionDenied(format!(
                    "could not obtain input control ({e}). On macOS grant Accessibility \
                     under Privacy & Security; on Wayland allow the Remote Desktop prompt."
                ))
            })?);
        }

        let enigo = guard.as_mut().expect("just initialized");
        match f(enigo) {
            Ok(value) => Ok(value),
            Err(err) => {
                // A dead portal session cannot be revived in place; drop it so the
                // next attempt renegotiates rather than failing forever.
                *guard = None;
                Err(err)
            }
        }
    }

    /// Open the input connection ahead of time.
    ///
    /// Called when a dictation session starts so the portal handshake overlaps with
    /// the user speaking instead of delaying the insertion at the end.
    pub fn warm_up() -> Result<(), InsertError> {
        with_input(|_| Ok(()))
    }

    /// Type the text directly, character by character. Never touches the clipboard.
    pub fn type_text(text: &str) -> Result<(), InsertError> {
        with_input(|enigo| {
            enigo
                .text(text)
                .map_err(|e| InsertError::Backend(format!("could not type text: {e}")))
        })
    }

    /// Put the text on the clipboard, synthesize paste, then put back whatever was
    /// there before.
    pub fn paste_text(text: &str) -> Result<(), InsertError> {
        let mut clipboard = arboard::Clipboard::new()
            .map_err(|e| InsertError::Backend(format!("no clipboard access: {e}")))?;

        // Text-only: restoring an image or arbitrary flavour is not something
        // arboard can round-trip faithfully, so we only promise to restore text.
        let previous = clipboard.get_text().ok();

        clipboard
            .set_text(text)
            .map_err(|e| InsertError::Backend(format!("could not set clipboard: {e}")))?;

        let result = with_input(|enigo| {
            let modifier = paste_modifier();
            enigo
                .key(modifier, Direction::Press)
                .and_then(|()| enigo.key(Key::Unicode('v'), Direction::Click))
                .and_then(|()| enigo.key(modifier, Direction::Release))
                .map_err(|e| InsertError::Backend(format!("could not send paste: {e}")))
        });

        std::thread::sleep(CLIPBOARD_SETTLE);
        if let Some(previous) = previous {
            // Best effort: failing to restore the old clipboard must not turn a
            // successful insertion into a reported failure.
            let _ = clipboard.set_text(previous);
        }

        result
    }

    pub fn deliver(text: &str, method: InsertMethod) -> Result<(), InsertError> {
        if text.is_empty() {
            return Ok(());
        }
        match method {
            InsertMethod::Paste => paste_text(text),
            InsertMethod::Type => type_text(text),
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub use synthetic::{deliver, warm_up};

/// Copy only. Used where no synthetic input is available at all — the user is
/// told to paste themselves, which beats silently doing nothing.
pub fn copy_only(text: &str) -> Result<(), InsertError> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(|e| InsertError::Backend(format!("no clipboard access: {e}")))
}

/// Last-resort backend: a headless session, or a desktop that grants no input
/// simulation. Reports `insert: false` so the UI can say "copied — press
/// Ctrl+V" instead of claiming it typed anything.
pub struct ClipboardOnlyBackend;

#[async_trait]
impl TextInsertionBackend for ClipboardOnlyBackend {
    async fn insert(&self, text: &str, _method: InsertMethod) -> Result<(), InsertError> {
        copy_only(text)?;
        Err(InsertError::Unsupported(
            "no input simulation available; text copied to the clipboard".into(),
        ))
    }

    async fn replace_selection(&self, _text: &str) -> Result<(), InsertError> {
        Err(InsertError::Unsupported(
            "no input simulation available".into(),
        ))
    }

    async fn selected_text(&self) -> Result<Option<String>, InsertError> {
        Err(InsertError::Unsupported(
            "no accessibility API available".into(),
        ))
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            insert: false,
            smart_editing: false,
            backend: "clipboard-only",
            experimental: false,
            honours_insert_method: false,
            setup_required: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_is_the_default_method() {
        assert_eq!(InsertMethod::default(), InsertMethod::Type);
    }

    #[test]
    fn clipboard_only_admits_it_cannot_type() {
        let caps = ClipboardOnlyBackend.capabilities();
        assert!(!caps.insert);
        assert!(!caps.smart_editing);
    }

    // The synthetic-input tests only build where enigo does.
    #[cfg(not(target_os = "linux"))]
    mod synthetic {
        use super::super::synthetic::*;
        use crate::insertion::InsertMethod;

        #[test]
        fn paste_uses_the_platform_modifier() {
            let expected = if cfg!(target_os = "macos") {
                enigo::Key::Meta
            } else {
                enigo::Key::Control
            };
            assert_eq!(paste_modifier(), expected);
        }

        #[test]
        fn empty_text_is_a_no_op() {
            // Must not construct an Enigo (which would need a display) just to
            // deliver nothing.
            assert!(deliver("", InsertMethod::Paste).is_ok());
            assert!(deliver("", InsertMethod::Type).is_ok());
        }
    }
}
