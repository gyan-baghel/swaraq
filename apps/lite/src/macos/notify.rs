//! Notifications through `osascript` (`display notification`). No notification framework is linked:
//! those need a signed app bundle to work reliably, and a missing notification must never stop
//! dictation. The notification is attributed to Script Editor by macOS; that is a known limit of
//! this approach.

use crate::macos_pure::notification_script;
use std::process::{Command, Stdio};

/// Show a notification, without waiting for it and without ever failing.
pub fn show(summary: &str, body: &str) {
    let script = notification_script(summary, body);
    let spawned = Command::new("osascript")
        .arg("-e")
        .arg(script)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
    match spawned {
        // Reap the child so it does not linger as a zombie for the life of the daemon.
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(e) => log::debug!("could not run osascript: {e}"),
    }
}
