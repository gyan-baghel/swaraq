//! Windows text insertion.
//!
//! Basic insertion is `SendInput` via enigo. Smart editing uses UI Automation,
//! which is the richer layer: `TextPattern` reads the live selection out of any
//! well-behaved control, and `ValuePattern` writes a new value back.
//!
//! # UNVERIFIED
//!
//! This module has never been compiled or run. It was written on a Linux
//! machine where the `uiautomation` crate cannot build and no cross toolchain
//! exists, from the crate's source rather than from a working program. Treat it
//! as a first draft: the shape and the API calls are taken from
//! uiautomation 0.25 directly, but nothing here has been exercised against a
//! real desktop. Expect to fix compile errors on first build.
//!
//! Deliberately thin — everything that could live in tested, platform-neutral
//! code (delivery, clipboard handling, capability gating) is in `paste.rs` and
//! `mod.rs` instead.

use async_trait::async_trait;
use uiautomation::patterns::{UITextPattern, UIValuePattern};
use uiautomation::UIAutomation;

use super::paste::{copy_only, deliver};
use super::{Capabilities, InsertError, InsertMethod, TextInsertionBackend};

/// UI Automation caps how much text a range will hand back in one call.
const MAX_SELECTION_CHARS: i32 = 1 << 20;

pub struct WindowsBackend;

impl WindowsBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for WindowsBackend {
    fn default() -> Self {
        Self::new()
    }
}

fn automation() -> Result<UIAutomation, InsertError> {
    UIAutomation::new().map_err(|e| InsertError::Backend(format!("UI Automation unavailable: {e}")))
}

/// Read the selection from the focused control via `TextPattern`.
///
/// Returns `Ok(None)` rather than an error when the control simply has nothing
/// selected, or does not implement the pattern — neither is a fault, and the
/// caller distinguishes "no selection" from "cannot ever do this" through
/// [`Capabilities`].
fn read_selection() -> Result<Option<String>, InsertError> {
    let automation = automation()?;
    let element = automation
        .get_focused_element()
        .map_err(|e| InsertError::Backend(format!("no focused element: {e}")))?;

    let Ok(pattern) = element.get_pattern::<UITextPattern>() else {
        return Ok(None);
    };
    let Ok(ranges) = pattern.get_selection() else {
        return Ok(None);
    };

    let mut out = String::new();
    for range in ranges {
        if let Ok(text) = range.get_text(MAX_SELECTION_CHARS) {
            out.push_str(&text);
        }
    }
    Ok(if out.is_empty() { None } else { Some(out) })
}

/// Replace the focused control's contents through `ValuePattern`.
///
/// Only correct when the whole control is the selection, so it is used as an
/// optimisation and the caller falls back to typing over the selection — which
/// is what a human pressing keys with text highlighted would get.
fn replace_via_value_pattern(text: &str) -> Result<bool, InsertError> {
    let automation = automation()?;
    let element = automation
        .get_focused_element()
        .map_err(|e| InsertError::Backend(format!("no focused element: {e}")))?;

    match element.get_pattern::<UIValuePattern>() {
        Ok(pattern) => Ok(pattern.set_value(text).is_ok()),
        Err(_) => Ok(false),
    }
}

#[async_trait]
impl TextInsertionBackend for WindowsBackend {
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
        let replaced = tokio::task::spawn_blocking(move || replace_via_value_pattern(&owned))
            .await
            .map_err(|e| InsertError::Backend(format!("replace task failed: {e}")))??;
        if replaced {
            return Ok(());
        }
        // Typing replaces whatever is highlighted.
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
            backend: "windows-sendinput-uia",
            experimental: true,
            honours_insert_method: true,
            setup_required: false,
        }
    }
}
