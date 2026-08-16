//! Linux text insertion, for both Wayland and X11 sessions.
//!
//! **Wayland.** Synthetic input goes through the `org.freedesktop.portal.
//! RemoteDesktop` portal and libei, which enigo drives when built with the
//! `libei_tokio` feature. This needs no root, no udev rule and no ydotool — the
//! user approves a portal prompt once. The wlroots `virtual-keyboard` protocol
//! is *not* an option here: Mutter does not implement it.
//!
//! **X11.** Plain XTest through enigo, plus the PRIMARY selection, which makes
//! the smart-editing tier genuinely cheap on X11 — it is the one Linux
//! environment where reading the current selection is reliable.
//!
//! Smart editing is deliberately reported as unavailable on Wayland. The
//! remaining route would be AT-SPI, which reports selected text inconsistently
//! across GTK4, Qt and Electron; advertising it would mean an action that works
//! in some windows and silently misbehaves in others.

use async_trait::async_trait;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, CreateWindowAux, WindowClass};

use super::paste::{copy_only, deliver};
use super::{Capabilities, InsertError, InsertMethod, TextInsertionBackend};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Session {
    Wayland,
    X11,
}

pub struct LinuxBackend {
    session: Session,
}

impl LinuxBackend {
    pub fn wayland() -> Self {
        Self {
            session: Session::Wayland,
        }
    }

    pub fn x11() -> Self {
        Self {
            session: Session::X11,
        }
    }
}

/// Read the X11 PRIMARY selection — what the user currently has highlighted.
///
/// Done by hand rather than with a clipboard crate because arboard exposes
/// CLIPBOARD, not PRIMARY, and PRIMARY is precisely the "what is selected right
/// now" channel we want. Returns `Ok(None)` when nothing is selected.
fn x11_primary_selection() -> Result<Option<String>, InsertError> {
    let backend = |e: String| InsertError::Backend(e);

    let (conn, screen_num) =
        x11rb::connect(None).map_err(|e| backend(format!("no X11 connection: {e}")))?;
    let screen = &conn.setup().roots[screen_num];

    // A selection transfer needs a window to receive the reply on.
    let window = conn
        .generate_id()
        .map_err(|e| backend(format!("no X11 id: {e}")))?;
    conn.create_window(
        x11rb::COPY_DEPTH_FROM_PARENT,
        window,
        screen.root,
        0,
        0,
        1,
        1,
        0,
        WindowClass::INPUT_OUTPUT,
        screen.root_visual,
        &CreateWindowAux::new().event_mask(x11rb::protocol::xproto::EventMask::PROPERTY_CHANGE),
    )
    .map_err(|e| backend(format!("could not create X11 window: {e}")))?;

    let utf8 = conn
        .intern_atom(false, b"UTF8_STRING")
        .map_err(|e| backend(e.to_string()))?
        .reply()
        .map_err(|e| backend(e.to_string()))?
        .atom;
    let target = conn
        .intern_atom(false, b"WHISPER_SELECTION")
        .map_err(|e| backend(e.to_string()))?
        .reply()
        .map_err(|e| backend(e.to_string()))?
        .atom;

    conn.convert_selection(
        window,
        AtomEnum::PRIMARY.into(),
        utf8,
        target,
        x11rb::CURRENT_TIME,
    )
    .map_err(|e| backend(format!("selection request failed: {e}")))?;
    conn.flush().map_err(|e| backend(e.to_string()))?;

    // Wait for the owner to answer, but never block the app indefinitely: if
    // nothing owns PRIMARY, no SelectionNotify ever arrives.
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    loop {
        if std::time::Instant::now() > deadline {
            let _ = conn.destroy_window(window);
            return Ok(None);
        }
        match conn.poll_for_event() {
            Ok(Some(x11rb::protocol::Event::SelectionNotify(event))) => {
                if event.property == x11rb::NONE {
                    let _ = conn.destroy_window(window);
                    return Ok(None);
                }
                let reply = conn
                    .get_property(false, window, target, utf8, 0, u32::MAX / 4)
                    .map_err(|e| backend(e.to_string()))?
                    .reply()
                    .map_err(|e| backend(e.to_string()))?;
                let _ = conn.destroy_window(window);
                let text = String::from_utf8_lossy(&reply.value).into_owned();
                return Ok(if text.is_empty() { None } else { Some(text) });
            }
            Ok(Some(_)) => continue,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(10)),
            Err(e) => {
                let _ = conn.destroy_window(window);
                return Err(backend(format!("X11 event error: {e}")));
            }
        }
    }
}

#[async_trait]
impl TextInsertionBackend for LinuxBackend {
    async fn insert(&self, text: &str, method: InsertMethod) -> Result<(), InsertError> {
        let text = text.to_owned();
        // enigo and arboard are blocking, and libei negotiation can take a
        // moment; keeping it off the async runtime keeps the UI responsive.
        tokio::task::spawn_blocking(move || match deliver(&text, method) {
            Ok(()) => Ok(()),
            // If synthetic input is refused, still leave the text somewhere the
            // user can reach rather than losing the utterance entirely.
            Err(err) => {
                let _ = copy_only(&text);
                Err(err)
            }
        })
        .await
        .map_err(|e| InsertError::Backend(format!("insertion task failed: {e}")))?
    }

    async fn replace_selection(&self, text: &str) -> Result<(), InsertError> {
        if self.session == Session::Wayland {
            return Err(InsertError::Unsupported(
                "replacing the selection needs an accessibility API that GNOME Wayland \
                 does not expose reliably"
                    .into(),
            ));
        }
        // On X11, typing over a live selection replaces it — the same thing that
        // happens when a user types with text highlighted.
        self.insert(text, InsertMethod::Paste).await
    }

    async fn selected_text(&self) -> Result<Option<String>, InsertError> {
        if self.session == Session::Wayland {
            return Err(InsertError::Unsupported(
                "reading the selection needs an accessibility API that GNOME Wayland \
                 does not expose reliably"
                    .into(),
            ));
        }
        tokio::task::spawn_blocking(x11_primary_selection)
            .await
            .map_err(|e| InsertError::Backend(format!("selection task failed: {e}")))?
    }

    fn capabilities(&self) -> Capabilities {
        match self.session {
            Session::Wayland => Capabilities {
                insert: true,
                smart_editing: false,
                backend: "linux-wayland-libei",
                experimental: false,
                honours_insert_method: true,
                setup_required: false,
            },
            Session::X11 => Capabilities {
                insert: true,
                smart_editing: true,
                backend: "linux-x11-xtest",
                experimental: false,
                honours_insert_method: true,
                setup_required: false,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wayland_is_honest_about_smart_editing() {
        let caps = LinuxBackend::wayland().capabilities();
        assert!(caps.insert);
        assert!(!caps.smart_editing);
    }

    #[test]
    fn x11_offers_both_tiers() {
        let caps = LinuxBackend::x11().capabilities();
        assert!(caps.insert);
        assert!(caps.smart_editing);
    }

    #[tokio::test]
    async fn wayland_smart_editing_reports_unsupported_not_failure() {
        let backend = LinuxBackend::wayland();
        assert!(matches!(
            backend.selected_text().await,
            Err(InsertError::Unsupported(_))
        ));
        assert!(matches!(
            backend.replace_selection("x").await,
            Err(InsertError::Unsupported(_))
        ));
    }
}
