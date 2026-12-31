//! Typing text into the focused application with synthetic key events.
//!
//! Each piece of text is carried by one key press whose Unicode string is set with
//! `CGEventKeyboardSetUnicodeString`, which the application receives as typed characters whatever the
//! keyboard layout is. Hindi, Marathi and Urdu need nothing else. The clipboard is not touched.
//! Posting events needs the Accessibility permission.

use super::permissions;
use crate::config::PasteKey;
use crate::error::{Error, Result};
use crate::macos_pure::{FLAGS_MODIFIERS, KEY_RETURN, KEY_TAB, MAX_UNITS, Piece, pieces};
use crate::platform::{InsertStream, Inserter, PasteEach};
use crate::triggers::text_strokes;
use core_graphics::event::{CGEvent, CGEventFlags, CGEventTapLocation, EventField};
use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
use std::time::{Duration, Instant};

/// How long to wait for the user to let go of the shortcut's modifiers before typing.
const MODIFIER_WAIT: Duration = Duration::from_millis(1500);

/// Pause between key presses, so a long dictation is not one burst the application may drop.
const GAP: Duration = Duration::from_millis(2);

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// `kCGEventSourceStateCombinedSessionState` is 0.
    fn CGEventSourceFlagsState(state: i32) -> u64;
}

pub struct CgInserter;

impl Inserter for CgInserter {
    fn begin<'a>(
        &'a self,
        delay: Duration,
        key: PasteKey,
        _restore: bool,
    ) -> Result<Box<dyn InsertStream + 'a>> {
        Ok(Box::new(PasteEach::new(self, delay, key)))
    }

    fn paste(&self, text: &str, _delay: Duration, _key: PasteKey, _restore: bool) -> Result<()> {
        let strokes = text_strokes(text);
        if strokes.is_empty() {
            return Ok(());
        }
        if !permissions::accessibility_granted() {
            return Err(Error::Other(format!(
                "macOS has not allowed Vanuku Dictate to type: turn it on in {}",
                permissions::SETTINGS_HINT
            )));
        }
        // Typed characters with Ctrl or Option held would be shortcuts, not text.
        wait_for_modifiers_up(MODIFIER_WAIT);
        let source = CGEventSource::new(CGEventSourceStateID::HIDSystemState)
            .map_err(|()| Error::Other("could not create a keyboard event source".into()))?;
        for piece in pieces(&strokes, MAX_UNITS) {
            let (keycode, units) = match &piece {
                Piece::Text(units) => (0, Some(units.as_slice())),
                Piece::Enter => (KEY_RETURN, None),
                Piece::Tab => (KEY_TAB, None),
            };
            for down in [true, false] {
                let event = CGEvent::new_keyboard_event(source.clone(), keycode, down)
                    .map_err(|()| Error::Other("could not create a key event".into()))?;
                // Whatever modifiers the user still holds must not turn text into a shortcut.
                event.set_flags(CGEventFlags::empty());
                if let Some(units) = units {
                    event.set_string_from_utf16_unchecked(units);
                }
                // Tells our own event tap that this is not the user typing.
                event.set_integer_value_field(
                    EventField::EVENT_SOURCE_USER_DATA,
                    super::hotkey::OWN_EVENT,
                );
                event.post(CGEventTapLocation::HID);
            }
            std::thread::sleep(GAP);
        }
        Ok(())
    }
}

fn wait_for_modifiers_up(limit: Duration) {
    let started = Instant::now();
    while any_modifier_down() && started.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn any_modifier_down() -> bool {
    // SAFETY: no preconditions.
    let flags = unsafe { CGEventSourceFlagsState(0) };
    flags & FLAGS_MODIFIERS != 0
}
