//! Linux: everything that talks to the desktop through its portals (hotkey, input, clipboard,
//! notifications) and the files a desktop app leaves behind (desktop entry, autostart).
//!
//! Why portals and not `/dev/input` and `/dev/uinput`: they need no root grant, work on Wayland, and
//! the permission is asked once and remembered. The reasoning and the measurements are in
//! Architecture.md ("Spike results").

pub mod desktop;
pub mod notify;
pub mod portal;
pub mod settings;
pub mod shortcuts;
pub mod typist;

/// The application id. The desktop looks for `<id>.desktop` to identify us, so the two must match.
pub const APP_ID: &str = "com.vanuku.swaraq.Lite";
