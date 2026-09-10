//! System tray icon, and the close-button behaviour that depends on it.
//!
//! Dictation is only useful while the app is running — the hold key has to work
//! with the window shut — so closing the window hides it rather than quitting,
//! and Quit lives in the tray menu. Slack and every other resident app on Linux
//! work this way.
//!
//! # Why this is guarded rather than unconditional
//!
//! The app already survived the close button before any of this existed, but by
//! accident: `tauri-runtime-wry` exits only when the window map is *empty*, and
//! our hidden HUD window is still in it. The result was a live process with no
//! window, holding the single-instance bus name, so every later launch handed
//! off to it and exited silently.
//!
//! Hiding into a tray that does not exist is that same bug, made permanent.
//! GNOME has no native tray — Ubuntu only has one because it ships the
//! AppIndicators extension — so [`install`] reports whether the icon was really
//! created, and [`close_action`] refuses to hide when it was not.

use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

/// Set by [`install`] and read by the close handler.
pub struct TrayAvailable(pub bool);

/// What the close button should do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloseAction {
    /// Keep running in the tray.
    Hide,
    /// Quit for real.
    Quit,
}

/// The rule that stops us recreating the invisible-process bug.
///
/// Pure, so it is unit-tested rather than trusted: with no tray there is no way
/// back to a hidden window and no way to quit but `pkill`.
pub fn close_action(tray_available: bool) -> CloseAction {
    if tray_available {
        CloseAction::Hide
    } else {
        CloseAction::Quit
    }
}

/// Bring the main window back and focus it.
///
/// `set_focus` alone is not enough — a hidden window cannot take focus, so it
/// has to be shown first. This is also what the single-instance callback needs
/// when someone relaunches while the window is hidden.
pub fn show_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Stop everything that would otherwise outlive the process.
///
/// `AppHandle::exit` does not run destructors on detached threads, so the audio
/// device and the uinput virtual keyboard have to be released explicitly or the
/// keyboard lingers in the system's device list after the app is gone.
pub fn shutdown(app: &AppHandle) {
    if let Some(state) = app.try_state::<crate::dictation::DictationState>() {
        state.shutdown();
    }
    #[cfg(target_os = "linux")]
    crate::insertion::uinput::release_device();
}

static EXIT_REQUESTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static EXIT_READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
pub fn exit_ready() -> bool { EXIT_READY.load(std::sync::atomic::Ordering::SeqCst) }
/// Join dictation workers without blocking the desktop event loop.
pub fn quit(app: &AppHandle) {
    if EXIT_REQUESTED.swap(true, std::sync::atomic::Ordering::SeqCst) { return; }
    let app = app.clone();
    tauri::async_runtime::spawn_blocking(move || {
        shutdown(&app);
        EXIT_READY.store(true, std::sync::atomic::Ordering::SeqCst);
        app.exit(0);
    });
}

/// Build the tray icon. Returns false when the desktop has no tray to put it in.
pub fn install(app: &AppHandle) -> bool {
    let Ok(menu) = build_menu(app) else {
        return false;
    };

    let mut builder = TrayIconBuilder::with_id("main")
        .menu(&menu)
        .tooltip("Swaraq — hold Right Ctrl to dictate")
        // Left-click should reveal the window, which means the menu must not
        // also open on left-click or both would fire.
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "show" => show_main(app),
            "copy" => copy_last_transcript(app),
            "quit" => {
                quit(app);
            }
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                show_main(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }

    if let Err(e) = builder.build(app) {
        eprintln!("swaraq: tray icon could not be created ({e}); the close button will quit");
        return false;
    }

    // `build()` succeeding is not proof of a visible icon — it only means we
    // published one. Ask whether anything is listening.
    let visible = tray_host_present();
    if !visible {
        eprintln!(
            "swaraq: no tray host picked up the icon; the close button will quit instead of hiding"
        );
    }
    visible
}

/// Will a tray icon actually be displayed on this desktop?
///
/// `TrayIconBuilder::build()` succeeding proves only that we published an item;
/// it says nothing about whether anything is listening. The authoritative
/// answer is the StatusNotifierWatcher's `IsStatusNotifierHostRegistered`
/// property: false, or no watcher at all, means the icon goes nowhere.
///
/// This matters because hiding the window into a tray that is not there is the
/// exact bug this module exists to prevent.
#[cfg(target_os = "linux")]
fn tray_host_present() -> bool {
    use zbus::blocking::Connection;

    let Ok(connection) = Connection::session() else {
        // No session bus at all. Assume no tray rather than risk hiding.
        return false;
    };

    let reply = connection.call_method(
        Some("org.kde.StatusNotifierWatcher"),
        "/StatusNotifierWatcher",
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(
            "org.kde.StatusNotifierWatcher",
            "IsStatusNotifierHostRegistered",
        ),
    );

    // An error here is the normal "no tray" case: on a desktop without one the
    // well-known name simply does not exist.
    match reply {
        Ok(message) => message
            .body()
            .deserialize::<zbus::zvariant::Value>()
            .ok()
            .and_then(|v| bool::try_from(v).ok())
            .unwrap_or(false),
        Err(_) => false,
    }
}

#[cfg(not(target_os = "linux"))]
fn tray_host_present() -> bool {
    // Windows and macOS both have a real tray that is always there.
    true
}

fn build_menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    // Disabled, so it reads as a status line rather than something to click.
    let status = MenuItem::with_id(app, "status", status_text(), false, None::<&str>)?;
    let show = MenuItem::with_id(app, "show", "Show Swaraq", true, None::<&str>)?;
    let copy = MenuItem::with_id(app, "copy", "Copy last transcript", true, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;

    Menu::with_items(app, &[&status, &show, &copy, &separator, &quit])
}

/// One line describing whether dictation can actually work right now.
fn status_text() -> String {
    #[cfg(target_os = "linux")]
    {
        let status = crate::insertion::setup::status();
        if status.ready {
            "Hold Right Ctrl to dictate".to_string()
        } else {
            "Input access needed — open Settings".to_string()
        }
    }
    #[cfg(not(target_os = "linux"))]
    "Hold to dictate".to_string()
}

fn copy_last_transcript(app: &AppHandle) {
    let text = app
        .try_state::<crate::dictation::DictationState>()
        .map(|s| s.last_transcript())
        .unwrap_or_default();
    if text.is_empty() {
        return;
    }
    let _ = crate::insertion::paste::copy_only(&text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_a_tray_the_close_button_hides() {
        assert_eq!(close_action(true), CloseAction::Hide);
    }

    #[test]
    fn without_a_tray_the_close_button_quits() {
        // The regression guard. Hiding with no tray leaves a running process
        // with no window, no way back, and no way to quit but pkill — which is
        // exactly the bug this module exists to fix.
        assert_eq!(close_action(false), CloseAction::Quit);
    }
}
