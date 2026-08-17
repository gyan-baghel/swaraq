//! Hold-to-talk: watching the keyboard for a key being held down.
//!
//! Wayland deliberately gives applications no way to observe global key events,
//! and a GNOME custom keybinding fires once on press with no release — so
//! neither can express "hold to talk". Reading the evdev devices under
//! `/dev/input` sidesteps both, because it happens below the display server.
//!
//! # This reads your keyboard
//!
//! That is exactly as significant as it sounds, and it is why `logind` does not
//! grant it by default (its `uaccess` rule covers only joysticks). What is done
//! with that access here:
//!
//! - only the configured hotkey is acted on;
//! - no other key is stored, logged, counted or transmitted;
//! - nothing leaves the machine.
//!
//! What cannot honestly be claimed: the udev grant is to the *user account*, so
//! any program that user runs gains the same ability. Closing our file
//! descriptors does not change that.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, RwLock};
use std::time::Duration;

use evdev::{Device, EventSummary, KeyCode};

/// The key held to dictate.
///
/// A lone modifier on purpose. We can *read* the key but not swallow it, so
/// whatever is pressed also reaches the focused window — a chord like
/// Ctrl+Shift+Space would type a space into the user's document every time.
/// Right Ctrl types nothing and triggers nothing on its own. Wispr Flow picks
/// `fn` on macOS and `Ctrl+Win` on Windows for the same reason.
pub const HOLD_KEY: KeyCode = KeyCode::KEY_RIGHTCTRL;
static ACTIVE_HOLD_KEY: LazyLock<RwLock<KeyCode>> = LazyLock::new(|| RwLock::new(HOLD_KEY));

fn configured_hold_key() -> KeyCode {
    ACTIVE_HOLD_KEY.read().map(|key| *key).unwrap_or(HOLD_KEY)
}

#[tauri::command]
pub fn set_hold_key(key: String) -> Result<(), String> {
    let code = match key.as_str() {
        "right-ctrl" => KeyCode::KEY_RIGHTCTRL,
        "right-alt" => KeyCode::KEY_RIGHTALT,
        "caps-lock" => KeyCode::KEY_CAPSLOCK,
        _ => return Err("unsupported hold-to-talk key".into()),
    };
    *ACTIVE_HOLD_KEY.write().map_err(|_| "hold-key state poisoned")? = code;
    Ok(())
}

/// Our own virtual keyboard, which must never be treated as an input source.
/// Reading back what we type would feed transcripts into the hotkey logic.
const OWN_DEVICE_NAME: &str = "Swaraq Dictation Keyboard";

/// How often to look for keyboards plugged in after startup.
const RESCAN_INTERVAL: Duration = Duration::from_secs(5);

/// What happened to the hold key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HotkeyEvent {
    Pressed,
    Released,
}

/// Should this device be watched for the hold key?
///
/// Pure so the two rules that matter — it must be a keyboard, and it must not
/// be ours — are testable without any hardware.
pub fn is_watchable(name: Option<&str>, supports_hold_key: bool) -> bool {
    if !supports_hold_key {
        return false;
    }
    !matches!(name, Some(n) if n == OWN_DEVICE_NAME)
}

/// Map a raw evdev key value to an event.
///
/// evdev uses `2` for autorepeat, which arrives many times a second while a key
/// is held. Treating those as presses would restart dictation continuously, so
/// only a genuine transition counts.
pub fn classify(value: i32) -> Option<HotkeyEvent> {
    match value {
        1 => Some(HotkeyEvent::Pressed),
        0 => Some(HotkeyEvent::Released),
        _ => None,
    }
}

fn device_name(device: &Device) -> Option<String> {
    device.name().map(|n| n.to_string())
}

fn supports_hold_key(device: &Device) -> bool {
    device
        .supported_keys()
        .map(|keys| keys.contains(configured_hold_key()))
        .unwrap_or(false)
}

/// Open every keyboard we are allowed to read and can use.
fn open_keyboards() -> Vec<(std::path::PathBuf, Device)> {
    let Ok(entries) = std::fs::read_dir("/dev/input") else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if !path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with("event"))
            .unwrap_or(false)
        {
            continue;
        }
        // Unreadable devices are the normal case before the grant; not an error.
        let Ok(device) = Device::open(&path) else {
            continue;
        };
        if is_watchable(device_name(&device).as_deref(), supports_hold_key(&device)) {
            found.push((path, device));
        }
    }
    found
}

/// True when at least one keyboard can be read — i.e. the grant has happened.
pub fn keyboards_readable() -> bool {
    !open_keyboards().is_empty()
}

/// Watch the keyboard and report the hold key going down and up.
///
/// Spawns a supervisor that owns one reader thread per keyboard and rescans
/// periodically, so a keyboard plugged in later — or one that becomes readable
/// only after the udev grant — starts working without restarting the app.
/// Returns immediately.
pub fn listen(on_event: impl Fn(HotkeyEvent) + Send + Sync + 'static) {
    let callback = Arc::new(on_event);
    // Devices with a live reader. Each reader removes its own entry on exit,
    // so a rescan picks the device up again if it comes back.
    let watched: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));

    std::thread::Builder::new()
        .name("hotkey-supervisor".into())
        .spawn(move || loop {
            for (path, device) in open_keyboards() {
                {
                    let mut set = watched.lock().unwrap_or_else(|e| e.into_inner());
                    if !set.insert(path.clone()) {
                        continue; // already being read
                    }
                }

                let callback = Arc::clone(&callback);
                let reader_watched = Arc::clone(&watched);
                let reader_path = path.clone();
                let spawned = std::thread::Builder::new()
                    .name("hotkey-reader".into())
                    .spawn(move || {
                        read_device(device, callback.as_ref());
                        reader_watched
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .remove(&reader_path);
                    });
                if spawned.is_err() {
                    watched
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .remove(&path);
                }
            }
            std::thread::sleep(RESCAN_INTERVAL);
        })
        .expect("could not spawn the hotkey supervisor");
}

/// Blocking read loop for one device. Returns when the device goes away.
fn read_device(mut device: Device, on_event: &(impl Fn(HotkeyEvent) + ?Sized)) {
    loop {
        let events = match device.fetch_events() {
            Ok(events) => events,
            // Unplugged, or permission revoked: let the supervisor rescan.
            Err(_) => return,
        };
        for event in events {
            // Only the hold key is inspected. Every other keystroke is
            // discarded here, unexamined.
            if let EventSummary::Key(_, code, value) = event.destructure() {
                if code != configured_hold_key() {
                    continue;
                }
                if let Some(kind) = classify(value) {
                    on_event(kind);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn our_own_virtual_keyboard_is_never_watched() {
        // Otherwise typing a transcript would be read back as input, and a
        // transcript containing the hold key could loop.
        assert!(!is_watchable(Some(OWN_DEVICE_NAME), true));
    }

    #[test]
    fn the_filter_matches_the_device_we_actually_create() {
        // These live in different modules and are only equal by convention.
        // If they drift, the app reads its own synthetic keystrokes back and
        // a transcript containing Right Ctrl could loop — so pin them together.
        assert_eq!(OWN_DEVICE_NAME, crate::insertion::uinput::DEVICE_NAME);
    }

    #[test]
    fn real_keyboards_are_watched() {
        assert!(is_watchable(Some("AT Translated Set 2 keyboard"), true));
        assert!(is_watchable(Some("Some USB Keyboard"), true));
        // A device with no name is still usable if it has the key.
        assert!(is_watchable(None, true));
    }

    #[test]
    fn devices_without_the_hold_key_are_skipped() {
        // Mice, touchpads and the video bus all live in /dev/input too.
        assert!(!is_watchable(Some("Logitech Mouse"), false));
        assert!(!is_watchable(Some("Video Bus"), false));
    }

    #[test]
    fn autorepeat_is_not_a_press() {
        // Held keys emit value 2 many times a second; treating those as presses
        // would restart dictation continuously.
        assert_eq!(classify(2), None);
    }

    #[test]
    fn press_and_release_map_to_transitions() {
        assert_eq!(classify(1), Some(HotkeyEvent::Pressed));
        assert_eq!(classify(0), Some(HotkeyEvent::Released));
    }

    #[test]
    fn the_hold_key_is_inert_on_its_own() {
        // The key is read but not consumed, so it also reaches the focused
        // window. A lone modifier types nothing; a character key would.
        assert_eq!(HOLD_KEY, KeyCode::KEY_RIGHTCTRL);
    }
}
