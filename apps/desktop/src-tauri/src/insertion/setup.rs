//! Detecting and granting access to `/dev/uinput`.
//!
//! uinput injects input below the compositor, which is why it reaches every
//! window and never raises a permission prompt — but the device is root-owned
//! by default, so it needs a one-time grant.
//!
//! Handy's approach is to shell out to `ydotool` and do nothing when it is
//! absent, which fails silently. This module instead reports precisely what is
//! missing and can perform the grant itself behind a single polkit prompt.
//!
//! The grant uses udev's `uaccess` tag rather than a group. `systemd-logind`
//! then attaches an ACL for whoever owns the active session, so there is no
//! group to join and — unlike every ydotool guide — **no log-out and back in**.

use std::path::Path;

use serde::Serialize;

pub const UINPUT_DEVICE: &str = "/dev/uinput";
const MODULES_LOAD: &str = "/etc/modules-load.d/whisper-uinput.conf";
const UDEV_RULE: &str = "/etc/udev/rules.d/70-whisper-input.rules";

/// What is standing between us and being able to type.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct UinputStatus {
    /// The kernel module is loaded, so the device node can exist.
    pub module_loaded: bool,
    /// `/dev/uinput` exists.
    pub device_present: bool,
    /// We can actually open it for writing.
    pub writable: bool,
    /// At least one keyboard can be read, which hold-to-talk requires.
    pub keyboards_readable: bool,
    /// Active keyboard layout, e.g. `us`. `None` when it could not be read.
    pub layout: Option<String>,
    /// True when the layout is one whose keycodes we know how to produce.
    pub layout_supported: bool,
    /// Everything needed to type is in place.
    pub ready: bool,
    /// One sentence for the UI explaining the current state.
    pub detail: String,
}

/// Turn the raw facts into a status, including the sentence shown to the user.
///
/// Pure so the wording and the logic can be tested without a device.
pub fn describe(
    module_loaded: bool,
    device_present: bool,
    writable: bool,
    keyboards_readable: bool,
    layout: Option<String>,
) -> UinputStatus {
    let layout_supported = layout
        .as_deref()
        .map(super::uinput::layout_is_supported)
        .unwrap_or(false);
    // Both halves are needed: writing types the transcript, reading detects the
    // hold key. Typing alone leaves the in-app button as the only trigger.
    let ready = writable && keyboards_readable;

    let detail = if !writable && !keyboards_readable {
        if !module_loaded {
            "The uinput kernel module is not loaded.".to_string()
        } else {
            "Input access has not been granted yet.".to_string()
        }
    } else if !keyboards_readable {
        "Typing works, but the keyboard cannot be read, so hold-to-talk is unavailable \
         — use the button in the app."
            .to_string()
    } else if !writable {
        "The hold key is detected, but /dev/uinput is not writable, so transcripts \
         will be copied to the clipboard instead of typed."
            .to_string()
    } else if layout_supported {
        "Ready — hold Right Ctrl to dictate.".to_string()
    } else {
        match layout.as_deref() {
            Some(l) => format!(
                "Ready, but the '{l}' keyboard layout is not supported yet, so transcripts \
                 will be copied to the clipboard instead of typed."
            ),
            None => "Ready, but the keyboard layout could not be detected, so transcripts \
                     will be copied to the clipboard instead of typed."
                .to_string(),
        }
    };

    UinputStatus {
        module_loaded,
        device_present,
        writable,
        keyboards_readable,
        layout,
        layout_supported,
        ready,
        detail,
    }
}

/// Inspect the running system.
pub fn status() -> UinputStatus {
    let module_loaded = Path::new("/sys/class/misc/uinput").exists()
        || std::fs::read_to_string("/proc/modules")
            .map(|m| m.lines().any(|l| l.starts_with("uinput ")))
            .unwrap_or(false);
    let device_present = Path::new(UINPUT_DEVICE).exists();
    // Opening for write is the only honest test: permissions can come from the
    // mode bits or from an ACL, and only the kernel knows which applies to us.
    let writable = std::fs::OpenOptions::new()
        .write(true)
        .open(UINPUT_DEVICE)
        .is_ok();

    describe(
        module_loaded,
        device_present,
        writable,
        crate::hotkey::keyboards_readable(),
        detect_layout(),
    )
}

/// The privileged script, as text.
///
/// Pure so its content is reviewable and testable — this is the thing the user
/// is about to authorise, so it should hold no surprises.
pub fn setup_script() -> String {
    format!(
        r#"#!/bin/sh
# Installed by Whisper to allow typing transcripts into other applications.
# Remove {UDEV_RULE} and {MODULES_LOAD} to undo.
set -e

# Load now, and again on every boot.
modprobe uinput
printf 'uinput\n' > {MODULES_LOAD}

# `uaccess` makes systemd-logind grant an ACL to the active session's user, so
# no group membership and no re-login are required.
cat > {UDEV_RULE} <<'RULE'
# Lets this user type into other windows.
KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"

# Lets this user READ KEYBOARDS, which is how hold-to-talk detects the key
# being released. Read access to a keyboard is read access to everything typed
# on it, including passwords. It is granted to your user account, so any
# program you run gains the same ability. Delete this line to revoke it; the
# app then falls back to its in-app button.
SUBSYSTEM=="input", ENV{{ID_INPUT_KEYBOARD}}=="1", TAG+="uaccess"
RULE

udevadm control --reload-rules
udevadm trigger --name-match=uinput
udevadm trigger --subsystem-match=input
"#
    )
}

/// Where to stage a script that root is about to execute.
///
/// **Not `/tmp`.** It is world-writable (`drwxrwxrwt`), so on a multi-user
/// machine another user can pre-create the directory we are about to write
/// into and control what root then runs — a local privilege escalation.
/// `$XDG_RUNTIME_DIR` is `drwx------` and owned by this user, so nobody else
/// can reach it. Falling back to `/tmp` would reintroduce the hole, so if the
/// runtime directory is missing we refuse instead.
fn staging_dir() -> Result<std::path::PathBuf, String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        "XDG_RUNTIME_DIR is not set, so there is no private directory to stage \
         the setup script in. Refusing to use /tmp, which other users can write to."
            .to_string()
    })?;
    let dir = std::path::PathBuf::from(base).join("whisper-uinput-setup");
    std::fs::create_dir_all(&dir).map_err(|e| format!("cannot stage the setup script: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Belt and braces: the parent is already private.
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot secure the staging directory: {e}"))?;
    }
    Ok(dir)
}

fn stage_script() -> Result<std::path::PathBuf, String> {
    let script = staging_dir()?.join("setup.sh");
    std::fs::write(&script, setup_script())
        .map_err(|e| format!("cannot write the setup script: {e}"))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // Executable by the owner only; root runs it via pkexec.
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("cannot make the setup script executable: {e}"))?;
    }
    Ok(script)
}

/// Ask for the grant, via one graphical authentication prompt.
///
/// Returns the status afterwards so the caller can confirm it actually worked
/// rather than assuming success.
pub fn grant_access() -> Result<UinputStatus, String> {
    if status().writable {
        return Ok(status());
    }

    let script = stage_script()?;

    let output = std::process::Command::new("pkexec")
        .arg(&script)
        .output()
        .map_err(|e| format!("could not run pkexec: {e}"))?;

    if !output.status.success() {
        // 126 is polkit's "authentication failed or dismissed".
        let declined = output.status.code() == Some(126);
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if declined {
            "Authorisation was declined, so input access was not granted.".to_string()
        } else if stderr.is_empty() {
            "The setup script failed.".to_string()
        } else {
            format!("The setup script failed: {stderr}")
        });
    }

    let after = status();
    if !after.writable {
        return Err(
            "The setup ran but /dev/uinput is still not writable. A reboot may be needed."
                .to_string(),
        );
    }
    Ok(after)
}

/// The active keyboard layout.
///
/// GNOME's own setting is authoritative when present — `localectl` reports the
/// X11 configuration, which a GNOME session may have overridden.
pub fn detect_layout() -> Option<String> {
    if let Some(layout) = run(&[
        "gsettings",
        "get",
        "org.gnome.desktop.input-sources",
        "sources",
    ])
    .and_then(|out| parse_gnome_sources(&out))
    {
        return Some(layout);
    }
    run(&["localectl", "status"]).and_then(|out| parse_localectl(&out))
}

fn run(args: &[&str]) -> Option<String> {
    let output = std::process::Command::new(args[0])
        .args(&args[1..])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Parse `[('xkb', 'us'), ('xkb', 'de')]` — the first entry is the active one.
pub fn parse_gnome_sources(raw: &str) -> Option<String> {
    let (_, rest) = raw.split_once("('xkb', '")?;
    let (layout, _) = rest.split_once('\'')?;
    (!layout.is_empty()).then(|| layout.to_string())
}

/// Parse the `X11 Layout: us` line out of `localectl status`.
pub fn parse_localectl(raw: &str) -> Option<String> {
    raw.lines()
        .find_map(|line| line.trim().strip_prefix("X11 Layout:"))
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gnome_sources_takes_the_first_layout() {
        assert_eq!(
            parse_gnome_sources("[('xkb', 'us')]").as_deref(),
            Some("us")
        );
        assert_eq!(
            parse_gnome_sources("[('xkb', 'de'), ('xkb', 'us')]").as_deref(),
            Some("de")
        );
    }

    #[test]
    fn gnome_sources_tolerates_empty_and_non_xkb() {
        assert_eq!(parse_gnome_sources("@a(ss) []"), None);
        // An input-method source rather than a keyboard layout.
        assert_eq!(parse_gnome_sources("[('ibus', 'mozc-jp')]"), None);
    }

    #[test]
    fn localectl_layout_is_parsed() {
        let out = "   System Locale: LANG=en_IN\n       X11 Layout: us\n        X11 Model: pc105\n";
        assert_eq!(parse_localectl(out).as_deref(), Some("us"));
    }

    #[test]
    fn localectl_without_a_layout_yields_none() {
        assert_eq!(parse_localectl("   System Locale: LANG=en_IN\n"), None);
    }

    #[test]
    fn readiness_depends_on_writability_not_on_the_layout() {
        // An unsupported layout still counts as ready: insertion falls back to
        // the clipboard rather than being unavailable.
        let s = describe(true, true, true, true, Some("de".into()));
        assert!(s.ready);
        assert!(!s.layout_supported);
        assert!(s.detail.contains("clipboard"));
    }

    #[test]
    fn a_missing_kernel_module_is_named_specifically() {
        assert!(describe(false, false, false, false, None)
            .detail
            .contains("kernel module"));
    }

    #[test]
    fn both_halves_of_the_grant_are_required() {
        // Writing types the transcript; reading detects the hold key. Either
        // one alone is a partly working app, not a ready one.
        assert!(!describe(true, true, true, false, Some("us".into())).ready);
        assert!(!describe(true, true, false, true, Some("us".into())).ready);
        assert!(describe(true, true, true, true, Some("us".into())).ready);
    }

    #[test]
    fn a_partial_grant_says_which_half_is_missing() {
        // Typing works, keyboard unreadable: no hold-to-talk.
        let typing_only = describe(true, true, true, false, Some("us".into()));
        assert!(typing_only.detail.contains("hold-to-talk"));
        assert!(typing_only.detail.contains("button"));

        // Hold key detected, cannot type: transcript goes to the clipboard.
        let reading_only = describe(true, true, false, true, Some("us".into()));
        assert!(reading_only.detail.contains("clipboard"));
    }

    #[test]
    fn a_ready_system_says_so_plainly() {
        let s = describe(true, true, true, true, Some("us".into()));
        assert!(s.ready && s.layout_supported);
        assert!(s.detail.contains("hold Right Ctrl"));
    }

    #[test]
    fn the_keyboard_grant_is_narrowed_to_keyboards_and_explains_itself() {
        let script = setup_script();
        // Not every input device — mice and tablets have no business here.
        assert!(script.contains(r#"ENV{ID_INPUT_KEYBOARD}=="1""#));
        // The user authorises this script, so it must say what reading a
        // keyboard actually means rather than hiding behind "input access".
        assert!(script.contains("READ KEYBOARDS"));
        assert!(script.contains("passwords"));
        assert!(script.contains("revoke"));
    }

    #[test]
    fn the_script_grants_via_uaccess_not_a_group() {
        let script = setup_script();
        // A group grant would need a re-login; uaccess does not.
        assert!(script.contains(r#"TAG+="uaccess""#));
        assert!(!script.contains("groupadd"));
        assert!(!script.contains("usermod"));
        // Must survive a reboot as well as working immediately.
        assert!(script.contains("modprobe uinput"));
        assert!(script.contains(MODULES_LOAD));
        assert!(script.contains("udevadm control --reload-rules"));
    }

    #[test]
    fn the_script_is_never_staged_in_a_world_writable_directory() {
        // /tmp is drwxrwxrwt: another local user could pre-create our directory
        // and control what root executes. Only $XDG_RUNTIME_DIR will do.
        let dir = staging_dir().expect("XDG_RUNTIME_DIR should be set in a session");
        assert!(
            !dir.starts_with("/tmp"),
            "staged a root-executed script under /tmp: {}",
            dir.display()
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "staging directory is reachable by other users");
        }
    }

    #[test]
    fn staging_refuses_rather_than_falling_back_to_tmp() {
        // Removing the variable must produce an error, not a silent /tmp path.
        let saved = std::env::var_os("XDG_RUNTIME_DIR");
        // SAFETY: single-threaded test process; restored immediately below.
        unsafe { std::env::remove_var("XDG_RUNTIME_DIR") };
        let result = staging_dir();
        if let Some(v) = saved {
            unsafe { std::env::set_var("XDG_RUNTIME_DIR", v) };
        }
        assert!(result.is_err(), "fell back to an insecure directory");
    }

    #[test]
    fn the_script_says_how_to_undo_itself() {
        let script = setup_script();
        assert!(script.contains(UDEV_RULE));
        assert!(script.contains("Remove"));
    }
}
