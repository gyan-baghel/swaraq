//! Typing via a virtual keyboard on `/dev/uinput`.
//!
//! Injection happens below the compositor, so it reaches every window whatever
//! the toolkit or display server — including Chromium and terminals, which the
//! accessibility bus could not — and it never raises a permission prompt.
//!
//! Unlike Handy, which shells out to `ydotool`/`dotool` and does nothing when
//! they are missing, this opens the device itself and can grant its own access
//! (see [`super::setup`]).
//!
//! # What this cannot do
//!
//! uinput carries *scancodes*, not characters. The compositor turns a scancode
//! into a character using the user's keymap, so typing `a` means sending the
//! key that produces `a` **on their layout**. Two consequences, both handled by
//! falling back to the clipboard rather than typing something wrong:
//!
//! - Only US QWERTY is mapped here. Other layouts are detected and refused.
//! - Non-Latin scripts cannot be expressed as keycodes at all, which matters
//!   because the multilingual model covers Hindi, Japanese and Chinese.

use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use async_trait::async_trait;
use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, KeyCode, KeyEvent};

use super::paste::copy_only;
use super::{Capabilities, InsertError, InsertMethod, TextInsertionBackend};

/// Shown in `/proc/bus/input/devices` and in desktop device lists, so it needs
/// to be recognisable rather than cryptic.
pub(crate) const DEVICE_NAME: &str = "Swaraq Dictation Keyboard";

/// Pause between keystrokes. Applications can drop bursts of synthetic input;
/// ydotool defaults to 12 ms, which would take three seconds for a sentence.
/// This is the starting point, not a measured optimum.
const KEY_DELAY: Duration = Duration::from_millis(2);

/// Layouts whose scancodes we know how to produce.
const SUPPORTED_LAYOUTS: &[&str] = &["us"];

pub fn layout_is_supported(layout: &str) -> bool {
    SUPPORTED_LAYOUTS.contains(&layout)
}

/// The keycode and shift state that produce a character on US QWERTY.
///
/// Returns `None` for anything unmappable, which is the signal to fall back to
/// the clipboard instead of typing an approximation.
pub fn key_for(c: char) -> Option<(KeyCode, bool)> {
    use KeyCode as K;
    let unshifted = |k| Some((k, false));
    let shifted = |k| Some((k, true));

    match c {
        'a'..='z' => unshifted(letter_key(c)),
        'A'..='Z' => shifted(letter_key(c.to_ascii_lowercase())),
        '1' => unshifted(K::KEY_1),
        '2' => unshifted(K::KEY_2),
        '3' => unshifted(K::KEY_3),
        '4' => unshifted(K::KEY_4),
        '5' => unshifted(K::KEY_5),
        '6' => unshifted(K::KEY_6),
        '7' => unshifted(K::KEY_7),
        '8' => unshifted(K::KEY_8),
        '9' => unshifted(K::KEY_9),
        '0' => unshifted(K::KEY_0),
        '!' => shifted(K::KEY_1),
        '@' => shifted(K::KEY_2),
        '#' => shifted(K::KEY_3),
        '$' => shifted(K::KEY_4),
        '%' => shifted(K::KEY_5),
        '^' => shifted(K::KEY_6),
        '&' => shifted(K::KEY_7),
        '*' => shifted(K::KEY_8),
        '(' => shifted(K::KEY_9),
        ')' => shifted(K::KEY_0),
        ' ' => unshifted(K::KEY_SPACE),
        '\n' => unshifted(K::KEY_ENTER),
        '\t' => unshifted(K::KEY_TAB),
        '-' => unshifted(K::KEY_MINUS),
        '_' => shifted(K::KEY_MINUS),
        '=' => unshifted(K::KEY_EQUAL),
        '+' => shifted(K::KEY_EQUAL),
        '[' => unshifted(K::KEY_LEFTBRACE),
        '{' => shifted(K::KEY_LEFTBRACE),
        ']' => unshifted(K::KEY_RIGHTBRACE),
        '}' => shifted(K::KEY_RIGHTBRACE),
        '\\' => unshifted(K::KEY_BACKSLASH),
        '|' => shifted(K::KEY_BACKSLASH),
        ';' => unshifted(K::KEY_SEMICOLON),
        ':' => shifted(K::KEY_SEMICOLON),
        '\'' => unshifted(K::KEY_APOSTROPHE),
        '"' => shifted(K::KEY_APOSTROPHE),
        '`' => unshifted(K::KEY_GRAVE),
        '~' => shifted(K::KEY_GRAVE),
        ',' => unshifted(K::KEY_COMMA),
        '<' => shifted(K::KEY_COMMA),
        '.' => unshifted(K::KEY_DOT),
        '>' => shifted(K::KEY_DOT),
        '/' => unshifted(K::KEY_SLASH),
        '?' => shifted(K::KEY_SLASH),
        _ => None,
    }
}

fn letter_key(c: char) -> KeyCode {
    use KeyCode as K;
    const LETTERS: [KeyCode; 26] = [
        K::KEY_A,
        K::KEY_B,
        K::KEY_C,
        K::KEY_D,
        K::KEY_E,
        K::KEY_F,
        K::KEY_G,
        K::KEY_H,
        K::KEY_I,
        K::KEY_J,
        K::KEY_K,
        K::KEY_L,
        K::KEY_M,
        K::KEY_N,
        K::KEY_O,
        K::KEY_P,
        K::KEY_Q,
        K::KEY_R,
        K::KEY_S,
        K::KEY_T,
        K::KEY_U,
        K::KEY_V,
        K::KEY_W,
        K::KEY_X,
        K::KEY_Y,
        K::KEY_Z,
    ];
    LETTERS[(c as u8 - b'a') as usize]
}

/// Every character in `text` can be typed on the mapped layout.
pub fn can_type(text: &str) -> bool {
    text.chars().all(|c| key_for(c).is_some())
}

/// The first character that cannot be typed, for the explanatory message.
pub fn first_unmappable(text: &str) -> Option<char> {
    text.chars().find(|c| key_for(*c).is_none())
}

/// The virtual device, created once and kept for the life of the process.
///
/// Creating one makes the compositor handle a device-added event and
/// re-evaluate its input configuration; doing that per utterance is both
/// wasteful and visibly disruptive on some setups.
static DEVICE: OnceLock<Mutex<Option<VirtualDevice>>> = OnceLock::new();

fn device_slot() -> &'static Mutex<Option<VirtualDevice>> {
    DEVICE.get_or_init(|| Mutex::new(None))
}

fn build_device() -> Result<VirtualDevice, InsertError> {
    // Declare every key we might emit; the kernel rejects codes that were not
    // advertised at creation time.
    let mut keys = AttributeSet::<KeyCode>::new();
    keys.insert(KeyCode::KEY_LEFTSHIFT);
    for c in ' '..='~' {
        if let Some((code, _)) = key_for(c) {
            keys.insert(code);
        }
    }
    keys.insert(KeyCode::KEY_ENTER);
    keys.insert(KeyCode::KEY_TAB);

    let build = || -> std::io::Result<VirtualDevice> {
        VirtualDevice::builder()?
            .name(DEVICE_NAME)
            .with_keys(&keys)?
            .build()
    };

    build().map_err(|e| {
        // Permission denied and a missing node both mean the same thing to the
        // user: the one-time grant has not happened yet.
        if matches!(
            e.kind(),
            std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::NotFound
        ) {
            InsertError::SetupRequired(format!(
                "cannot open /dev/uinput ({e}). Grant input access in Settings."
            ))
        } else {
            InsertError::Backend(format!("cannot create the virtual keyboard: {e}"))
        }
    })
}

/// Drop the virtual keyboard.
///
/// The device is registered with the kernel, so without this it stays in the
/// system's input device list after the process exits — `AppHandle::exit` does
/// not unwind the threads holding it.
pub fn release_device() {
    if let Ok(mut slot) = device_slot().lock() {
        *slot = None;
    }
}

/// Type `text` as keystrokes. Blocking; callers run it off the async runtime.
fn type_text(text: &str) -> Result<(), InsertError> {
    let mut slot = device_slot()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if slot.is_none() {
        *slot = Some(build_device()?);
        // A freshly created device is not immediately visible to the
        // compositor; keystrokes sent too soon are silently dropped.
        std::thread::sleep(Duration::from_millis(200));
    }
    let device = slot.as_mut().expect("just created");

    let mut shift_held = false;
    let mut send = |code: KeyCode, pressed: bool| -> Result<(), InsertError> {
        device
            .emit(&[*KeyEvent::new(code, i32::from(pressed))])
            .map_err(|e| InsertError::Backend(format!("could not emit a key event: {e}")))
    };

    for c in text.chars() {
        let Some((code, needs_shift)) = key_for(c) else {
            // can_type() is checked before calling, so this is unreachable in
            // practice; skipping beats emitting the wrong character.
            continue;
        };
        if needs_shift && !shift_held {
            send(KeyCode::KEY_LEFTSHIFT, true)?;
            shift_held = true;
        } else if !needs_shift && shift_held {
            send(KeyCode::KEY_LEFTSHIFT, false)?;
            shift_held = false;
        }
        send(code, true)?;
        send(code, false)?;
        std::thread::sleep(KEY_DELAY);
    }
    if shift_held {
        send(KeyCode::KEY_LEFTSHIFT, false)?;
    }
    Ok(())
}

pub struct UinputBackend;

impl UinputBackend {
    pub fn new() -> Self {
        Self
    }
}

impl Default for UinputBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl TextInsertionBackend for UinputBackend {
    async fn insert(&self, text: &str, _method: InsertMethod) -> Result<(), InsertError> {
        if text.is_empty() {
            return Ok(());
        }

        // Decide before touching the device: a partially typed transcript is
        // worse than one the user pastes.
        let layout = super::setup::detect_layout();
        let layout_ok = layout.as_deref().map(layout_is_supported).unwrap_or(false);

        if !layout_ok || !can_type(text) {
            let reason = if !layout_ok {
                match layout {
                    Some(l) => format!("the '{l}' keyboard layout is not supported yet"),
                    None => "the keyboard layout could not be detected".to_string(),
                }
            } else {
                let c = first_unmappable(text).unwrap_or('?');
                format!("{c:?} cannot be typed as a keystroke")
            };
            copy_only(text)?;
            return Err(InsertError::CopiedInstead(reason));
        }

        let owned = text.to_owned();
        tokio::task::spawn_blocking(move || match type_text(&owned) {
            Ok(()) => Ok(()),
            Err(err) => {
                // Never lose the transcript because typing failed.
                let _ = copy_only(&owned);
                Err(err)
            }
        })
        .await
        .map_err(|e| InsertError::Backend(format!("typing task failed: {e}")))?
    }

    async fn replace_selection(&self, text: &str) -> Result<(), InsertError> {
        // Typing over a live selection replaces it, exactly as it would if the
        // user typed with text highlighted.
        self.insert(text, InsertMethod::Type).await
    }

    async fn selected_text(&self) -> Result<Option<String>, InsertError> {
        Err(InsertError::Unsupported(
            "uinput can only send input, not read the screen".into(),
        ))
    }

    fn capabilities(&self) -> Capabilities {
        let status = super::setup::status();
        Capabilities {
            insert: status.ready,
            // Write-only by nature: there is nothing to read back.
            smart_editing: false,
            backend: "linux-uinput",
            experimental: false,
            // Text is typed directly, so paste-versus-type is not a choice here.
            honours_insert_method: false,
            setup_required: !status.ready,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lowercase_letters_need_no_shift() {
        assert_eq!(key_for('a'), Some((KeyCode::KEY_A, false)));
        assert_eq!(key_for('z'), Some((KeyCode::KEY_Z, false)));
    }

    #[test]
    fn uppercase_is_the_same_key_with_shift() {
        assert_eq!(key_for('A'), Some((KeyCode::KEY_A, true)));
        assert_eq!(key_for('Q'), Some((KeyCode::KEY_Q, true)));
    }

    #[test]
    fn digits_and_their_shifted_symbols_share_a_key() {
        assert_eq!(key_for('1'), Some((KeyCode::KEY_1, false)));
        assert_eq!(key_for('!'), Some((KeyCode::KEY_1, true)));
        assert_eq!(key_for('0'), Some((KeyCode::KEY_0, false)));
        assert_eq!(key_for(')'), Some((KeyCode::KEY_0, true)));
    }

    #[test]
    fn punctuation_a_transcript_actually_contains_is_mapped() {
        // Nemotron emits these routinely; a gap here would send whole
        // sentences to the clipboard.
        for c in ". , ' \" ? ! : ; -".split_whitespace() {
            let c = c.chars().next().unwrap();
            assert!(key_for(c).is_some(), "{c:?} is not mapped");
        }
        assert!(can_type("Hello, world! It's 42% done -- really?"));
    }

    #[test]
    fn every_printable_ascii_is_mapped() {
        // The virtual device advertises keys by walking this same range, so a
        // gap would mean advertising one set and emitting another.
        for c in ' '..='~' {
            assert!(key_for(c).is_some(), "{c:?} ({}) is not mapped", c as u32);
        }
    }

    #[test]
    fn non_latin_scripts_are_refused_rather_than_approximated() {
        assert!(key_for('न').is_none());
        assert!(key_for('日').is_none());
        assert!(key_for('é').is_none());
        assert!(key_for('—').is_none());
        assert!(!can_type("नमस्ते"));
        assert_eq!(first_unmappable("hello नमस्ते"), Some('न'));
    }

    #[test]
    fn plain_ascii_reports_nothing_unmappable() {
        assert_eq!(first_unmappable("plain ascii text"), None);
    }

    #[test]
    fn only_layouts_with_a_keycode_table_are_claimed() {
        assert!(layout_is_supported("us"));
        assert!(!layout_is_supported("de"));
        assert!(!layout_is_supported("dvorak"));
        assert!(!layout_is_supported(""));
    }
}

/// Coordinator delivery: cancellation boundaries and conservative event receipts.
/// Unlike the generic insertion command, this never silently copies a fragment.
pub(crate) fn type_controlled(
    text: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> crate::dictation::delivery::Receipt {
    use crate::dictation::delivery::Receipt;
    if !super::setup::detect_layout()
        .as_deref()
        .is_some_and(layout_is_supported)
        || !can_type(text)
    {
        return Receipt::failed(
            "This text or keyboard layout cannot be typed; use Copy text instead",
        );
    }
    let mut slot = match device_slot().lock() {
        Ok(slot) => slot,
        Err(_) => return Receipt::failed("Input device unavailable"),
    };
    if slot.is_none() {
        match build_device() {
            Ok(device) => *slot = Some(device),
            Err(e) => return Receipt::failed(e),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let device = slot.as_mut().unwrap();
    let receipt = type_events(
        text,
        cancel,
        |code, pressed| {
            device
                .emit(&[*KeyEvent::new(code, i32::from(pressed))])
                .map_err(|e| e.to_string())
        },
        || std::thread::sleep(KEY_DELAY),
    );
    // Destroy a failed virtual device as a final safeguard against stuck keys.
    if receipt.error.is_some() {
        slot.take();
    }
    receipt
}

fn type_events(
    text: &str,
    cancel: &std::sync::atomic::AtomicBool,
    mut send: impl FnMut(KeyCode, bool) -> Result<(), String>,
    mut delay: impl FnMut(),
) -> crate::dictation::delivery::Receipt {
    use crate::dictation::delivery::Receipt;
    use std::sync::atomic::Ordering;
    let mut receipt = Receipt::default();
    let mut shift = false;
    let mut held = None;
    let mut attempted = false;
    let result = (|| -> Result<(), String> {
        for c in text.chars() {
            if cancel.load(Ordering::SeqCst) {
                return Err("Insertion cancelled".into());
            }
            let (code, needs_shift) = key_for(c).ok_or("Unmappable character")?;
            if shift != needs_shift {
                // Retain cleanup obligation even if a shift transition fails.
                if needs_shift {
                    shift = true;
                }
                send(KeyCode::KEY_LEFTSHIFT, needs_shift)?;
                shift = needs_shift;
            }
            held = Some(code);
            attempted = true;
            send(code, true)?;
            send(code, false)?;
            held = None;
            attempted = false;
            receipt.emitted += 1;
            delay();
        }
        Ok(())
    })();
    if let Err(e) = result {
        receipt.error = Some(e);
        receipt.uncertain = attempted;
    }
    if let Some(code) = held {
        if let Err(e) = send(code, false) {
            receipt.error = Some(e);
            receipt.uncertain = true;
        }
    }
    if shift {
        if let Err(e) = send(KeyCode::KEY_LEFTSHIFT, false) {
            receipt.error = Some(e);
            receipt.uncertain = true;
        }
    }
    receipt
}

#[cfg(test)]
mod delivery_tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    #[test]
    fn cancellation_keeps_known_prefix_and_releases_modifiers() {
        let cancel = AtomicBool::new(false);
        let mut events = vec![];
        let receipt = type_events(
            "AB",
            &cancel,
            |key, down| {
                events.push((key, down));
                Ok(())
            },
            || cancel.store(true, Ordering::SeqCst),
        );
        assert_eq!(receipt.emitted, 1);
        assert!(!receipt.uncertain);
        assert!(receipt.error.is_some());
        assert_eq!(events.last(), Some(&(KeyCode::KEY_LEFTSHIFT, false)));
        assert!(!events.contains(&(KeyCode::KEY_B, true)));
    }
    #[test]
    fn failed_key_up_is_uncertain_and_cleanup_is_attempted() {
        let mut calls = 0;
        let mut events = vec![];
        let receipt = type_events(
            "ab",
            &AtomicBool::new(false),
            |key, down| {
                calls += 1;
                events.push((key, down));
                if calls == 2 {
                    Err("device failure".into())
                } else {
                    Ok(())
                }
            },
            || {},
        );
        assert!(receipt.uncertain);
        assert_eq!(receipt.emitted, 0);
        assert_eq!(events.last(), Some(&(KeyCode::KEY_A, false)));
        assert!(!events.contains(&(KeyCode::KEY_B, true)));
    }
    #[test]
    fn failed_shift_release_is_retried_during_cleanup() {
        let mut releases = 0;
        let receipt = type_events(
            "Aa",
            &AtomicBool::new(false),
            |key, down| {
                if key == KeyCode::KEY_LEFTSHIFT && !down {
                    releases += 1;
                    if releases == 1 {
                        return Err("temporary failure".into());
                    }
                }
                Ok(())
            },
            || {},
        );
        assert_eq!(receipt.emitted, 1);
        assert_eq!(releases, 2);
        assert!(receipt.error.is_some());
    }
}
