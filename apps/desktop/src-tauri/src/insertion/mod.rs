//! Putting transcribed text into whatever application the user is focused on.
//!
//! One interface, the best native mechanism behind it per OS. The public shape
//! is deliberately identical to `src/services/insertion.ts` on the frontend.
//!
//! Two tiers:
//! - **basic insertion** — `insert`, which every platform supports
//! - **smart editing** — `selected_text` / `replace_selection`, which depends on
//!   an accessibility API and is genuinely unavailable in some environments
//!
//! Rather than fail at the point of use, each backend reports [`Capabilities`]
//! so the UI can disable what will not work on this machine.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

pub mod paste;

#[cfg(target_os = "linux")]
pub mod linux;
#[cfg(target_os = "macos")]
pub mod macos;
#[cfg(target_os = "linux")]
pub mod setup;
#[cfg(target_os = "linux")]
pub mod uinput;
#[cfg(target_os = "windows")]
pub mod windows;

#[derive(Debug, thiserror::Error)]
pub enum InsertError {
    /// The platform genuinely cannot do this — not a failure, a missing feature.
    #[error("not supported on this system: {0}")]
    Unsupported(String),
    /// The OS refused: portal denied, macOS Accessibility not granted, etc.
    #[error("permission denied: {0}")]
    PermissionDenied(String),
    /// A one-time grant is missing and the user can fix it from Settings.
    #[error("{0}")]
    SetupRequired(String),
    /// Not a failure: the text could not be typed, so it is on the clipboard
    /// and the user needs to paste it. The transcript is never lost.
    #[error("copied to the clipboard — press Ctrl+V ({0})")]
    CopiedInstead(String),
    #[error("{0}")]
    Backend(String),
}

impl serde::Serialize for InsertError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

/// How text should be delivered to the focused application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum InsertMethod {
    /// Put the text on the clipboard and synthesize the paste shortcut. Fast
    /// and atomic — long text appears at once instead of visibly typing — but
    /// it takes over the clipboard, and restoring the previous value races the
    /// target application, which reads the clipboard whenever its own event
    /// loop gets to it. No fixed delay can win that race reliably.
    Paste,
    /// Synthesize the characters directly.
    ///
    /// The default: it never touches the clipboard, so the restore race cannot
    /// happen and nothing the user copied is disturbed. Slower and visible for
    /// long text, and a few applications drop fast synthetic keys — `Paste`
    /// remains available for those.
    #[default]
    Type,
}

/// What a backend can actually do here, so the UI never offers a dead action.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub insert: bool,
    pub smart_editing: bool,
    /// Identifier for display and bug reports, e.g. `linux-wayland-libei`.
    pub backend: &'static str,
    /// True when this backend has never been verified on real hardware.
    pub experimental: bool,
    /// Whether [`InsertMethod`] means anything here. uinput types directly, so
    /// paste-versus-type is not a choice the user should be offered on Linux.
    pub honours_insert_method: bool,
    /// A one-time system grant is missing; the UI should offer to perform it.
    pub setup_required: bool,
}

#[async_trait]
pub trait TextInsertionBackend: Send + Sync {
    async fn insert(&self, text: &str, method: InsertMethod) -> Result<(), InsertError>;
    async fn replace_selection(&self, text: &str) -> Result<(), InsertError>;
    async fn selected_text(&self) -> Result<Option<String>, InsertError>;
    fn capabilities(&self) -> Capabilities;
}

/// Which concrete backend to construct. Split out from construction so the
/// decision is a pure function and can be unit-tested without a desktop.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackendKind {
    LinuxWayland,
    LinuxX11,
    Windows,
    Mac,
    /// No synthetic input available: copy the text and tell the user to paste.
    ClipboardOnly,
}

/// The environment facts backend selection depends on.
#[derive(Clone, Copy, Debug, Default)]
pub struct Environment {
    pub os: Os,
    /// Value of `XDG_SESSION_TYPE`, lowercased.
    pub session_type: Option<&'static str>,
    /// Whether `WAYLAND_DISPLAY` is set.
    pub wayland_display: bool,
    /// Whether `DISPLAY` is set (X11 or Xwayland).
    pub x_display: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Os {
    #[default]
    Linux,
    Windows,
    Mac,
}

/// Pure backend selection.
///
/// On Linux the session type is authoritative when present; `WAYLAND_DISPLAY`
/// is the fallback signal. X11 is preferred only when there is no Wayland
/// session at all — under Xwayland, `DISPLAY` is set even though synthetic X11
/// input cannot reach native Wayland windows.
pub fn select_backend(env: Environment) -> BackendKind {
    match env.os {
        Os::Windows => BackendKind::Windows,
        Os::Mac => BackendKind::Mac,
        Os::Linux => match env.session_type {
            Some("wayland") => BackendKind::LinuxWayland,
            Some("x11") => BackendKind::LinuxX11,
            _ if env.wayland_display => BackendKind::LinuxWayland,
            _ if env.x_display => BackendKind::LinuxX11,
            _ => BackendKind::ClipboardOnly,
        },
    }
}

pub fn detect_environment() -> Environment {
    Environment {
        os: if cfg!(target_os = "windows") {
            Os::Windows
        } else if cfg!(target_os = "macos") {
            Os::Mac
        } else {
            Os::Linux
        },
        session_type: match std::env::var("XDG_SESSION_TYPE")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str()
        {
            "wayland" => Some("wayland"),
            "x11" => Some("x11"),
            _ => None,
        },
        wayland_display: std::env::var_os("WAYLAND_DISPLAY").is_some(),
        x_display: std::env::var_os("DISPLAY").is_some(),
    }
}

/// Build the backend for this machine.
pub fn backend_for(kind: BackendKind) -> Box<dyn TextInsertionBackend> {
    match kind {
        // Both Linux sessions use uinput: it injects below the compositor, so
        // Wayland and X11 need no distinction. The portal path is kept behind
        // an env var until uinput has proven itself on real windows.
        #[cfg(target_os = "linux")]
        BackendKind::LinuxWayland | BackendKind::LinuxX11 => {
            if std::env::var_os("WHISPER_USE_PORTAL").is_some() {
                match kind {
                    BackendKind::LinuxX11 => Box::new(linux::LinuxBackend::x11()),
                    _ => Box::new(linux::LinuxBackend::wayland()),
                }
            } else {
                Box::new(uinput::UinputBackend::new())
            }
        }
        #[cfg(target_os = "windows")]
        BackendKind::Windows => Box::new(windows::WindowsBackend::new()),
        #[cfg(target_os = "macos")]
        BackendKind::Mac => Box::new(macos::MacOsBackend::new()),
        _ => Box::new(paste::ClipboardOnlyBackend),
    }
}

pub fn detect() -> Box<dyn TextInsertionBackend> {
    backend_for(select_backend(detect_environment()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn linux(session: Option<&'static str>, wl: bool, x: bool) -> Environment {
        Environment {
            os: Os::Linux,
            session_type: session,
            wayland_display: wl,
            x_display: x,
        }
    }

    #[test]
    fn session_type_wins_on_linux() {
        assert_eq!(
            select_backend(linux(Some("wayland"), true, true)),
            BackendKind::LinuxWayland
        );
        assert_eq!(
            select_backend(linux(Some("x11"), false, true)),
            BackendKind::LinuxX11
        );
    }

    #[test]
    fn xwayland_does_not_masquerade_as_x11() {
        // DISPLAY is set under Xwayland, but XTest cannot reach native Wayland
        // windows, so a Wayland session must still pick the Wayland backend.
        assert_eq!(
            select_backend(linux(None, true, true)),
            BackendKind::LinuxWayland
        );
    }

    #[test]
    fn falls_back_to_x11_then_clipboard() {
        assert_eq!(
            select_backend(linux(None, false, true)),
            BackendKind::LinuxX11
        );
        assert_eq!(
            select_backend(linux(None, false, false)),
            BackendKind::ClipboardOnly
        );
    }

    #[test]
    fn other_platforms_are_unambiguous() {
        let win = Environment {
            os: Os::Windows,
            ..Default::default()
        };
        let mac = Environment {
            os: Os::Mac,
            ..Default::default()
        };
        assert_eq!(select_backend(win), BackendKind::Windows);
        assert_eq!(select_backend(mac), BackendKind::Mac);
    }

    #[test]
    fn clipboard_only_reports_no_smart_editing() {
        let caps = paste::ClipboardOnlyBackend.capabilities();
        assert!(!caps.smart_editing);
        assert!(!caps.insert);
    }
}
