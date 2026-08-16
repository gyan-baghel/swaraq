//! macOS text insertion.
//!
//! Basic insertion is `CGEvent` via enigo. Smart editing uses the Accessibility
//! API: `kAXFocusedUIElement` off the system-wide element, then
//! `kAXSelectedText` to read and write the selection.
//!
//! # UNVERIFIED
//!
//! This module has never been compiled or run. It was written on a Linux
//! machine where `accessibility-ng` and CoreFoundation cannot build and no
//! cross toolchain exists, from the crate's source rather than from a working
//! program. Treat it as a first draft: the attribute names and call shapes come
//! from accessibility-ng 0.1.6 directly, but nothing here has been exercised on
//! a Mac. Expect to fix compile errors on first build.
//!
//! # Permissions
//!
//! Synthetic input and the Accessibility API both require the app to be granted
//! Accessibility access under System Settings → Privacy & Security. Until then,
//! `CGEvent` posts are silently swallowed — no error, simply nothing happens —
//! which is why [`MacOsBackend::has_permission`] is checked up front rather than
//! letting insertion appear to succeed. enigo's `Settings::
//! open_prompt_to_get_permissions` default also raises the system prompt.

use accessibility::{AXAttribute, AXUIElement};
use async_trait::async_trait;
use core_foundation::string::CFString;

use super::paste::{copy_only, deliver};
use super::{Capabilities, InsertError, InsertMethod, TextInsertionBackend};

pub struct MacOsBackend;

impl MacOsBackend {
    pub fn new() -> Self {
        Self
    }

    /// Whether the Accessibility API answers at all. Used to distinguish "not
    /// permitted yet" from "this control has no selection".
    pub fn has_permission() -> bool {
        AXUIElement::system_wide()
            .attribute(&AXAttribute::focused_uielement())
            .is_ok()
    }
}

impl Default for MacOsBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn focused_element() -> Result<AXUIElement, InsertError> {
    AXUIElement::system_wide()
        .attribute(&AXAttribute::focused_uielement())
        .map_err(|e| {
            InsertError::PermissionDenied(format!(
                "no focused element ({e:?}). Grant Accessibility access under \
                 System Settings → Privacy & Security."
            ))
        })
}

fn read_selection() -> Result<Option<String>, InsertError> {
    let element = focused_element()?;
    match element.attribute(&AXAttribute::selected_text()) {
        Ok(text) => {
            let text = text.to_string();
            Ok(if text.is_empty() { None } else { Some(text) })
        }
        // A control without selectable text is not an error.
        Err(_) => Ok(None),
    }
}

/// Write directly to `kAXSelectedText`, which replaces the selection in place.
/// Returns false when the control refuses, so the caller can fall back.
fn write_selection(text: &str) -> Result<bool, InsertError> {
    let element = focused_element()?;
    Ok(element
        .set_attribute(&AXAttribute::selected_text(), CFString::new(text))
        .is_ok())
}

#[async_trait]
impl TextInsertionBackend for MacOsBackend {
    async fn insert(&self, text: &str, method: InsertMethod) -> Result<(), InsertError> {
        let text = text.to_owned();
        tokio::task::spawn_blocking(move || match deliver(&text, method) {
            Ok(()) => Ok(()),
            Err(err) => {
                let _ = copy_only(&text);
                Err(err)
            }
        })
        .await
        .map_err(|e| InsertError::Backend(format!("insertion task failed: {e}")))?
    }

    async fn replace_selection(&self, text: &str) -> Result<(), InsertError> {
        let owned = text.to_owned();
        let replaced = tokio::task::spawn_blocking(move || write_selection(&owned))
            .await
            .map_err(|e| InsertError::Backend(format!("replace task failed: {e}")))??;
        if replaced {
            return Ok(());
        }
        self.insert(text, InsertMethod::Paste).await
    }

    async fn selected_text(&self) -> Result<Option<String>, InsertError> {
        tokio::task::spawn_blocking(read_selection)
            .await
            .map_err(|e| InsertError::Backend(format!("selection task failed: {e}")))?
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            insert: true,
            smart_editing: true,
            backend: "macos-cgevent-ax",
            experimental: true,
            honours_insert_method: true,
            setup_required: false,
        }
    }
}
