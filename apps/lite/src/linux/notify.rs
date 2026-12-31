//! Desktop notifications, for the few things the user must be told: ready, and what went wrong.

use super::APP_ID;
use std::collections::HashMap;
use zbus::blocking::Connection;
use zbus::zvariant::Value;

/// Show a notification. Failures are logged and otherwise ignored: a missing notification daemon
/// must never stop dictation.
pub fn show(conn: &Connection, summary: &str, body: &str) {
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("desktop-entry", Value::from(APP_ID));
    let result = conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &(
            "Vanuku Dictate",
            0u32,
            "audio-input-microphone",
            summary,
            body,
            Vec::<&str>::new(),
            hints,
            6000i32,
        ),
    );
    if let Err(e) = result {
        log::warn!("could not show a notification: {e}");
    }
}
