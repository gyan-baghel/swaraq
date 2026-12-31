//! Typing text into the focused window with `SendInput`.
//!
//! Each UTF-16 unit is sent as a Unicode key event (`KEYEVENTF_UNICODE`), which the application
//! receives as a typed character whatever the keyboard layout is. Hindi, Marathi and Urdu need
//! nothing else. The clipboard is not touched.

use crate::config::PasteKey;
use crate::error::{Error, Result};
use crate::platform::{InsertStream, Inserter, PasteEach};
use crate::triggers::{Stroke, text_strokes};
use std::time::{Duration, Instant};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, SendInput, VK_CONTROL, VK_LWIN, VK_MENU, VK_RETURN, VK_RWIN, VK_SHIFT,
    VK_TAB,
};

/// Keystrokes per `SendInput` call, so a long dictation is not one enormous request.
const BATCH: usize = 200;

/// How long to wait for the user to let go of the shortcut's modifiers before typing.
const MODIFIER_WAIT: Duration = Duration::from_millis(1500);

pub struct SendInputInserter;

impl Inserter for SendInputInserter {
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
        // Typed characters with Ctrl or Alt held would be shortcuts, not text.
        wait_for_modifiers_up(MODIFIER_WAIT);
        let inputs: Vec<INPUT> = strokes.iter().flat_map(|s| events_for(*s)).collect();
        for batch in inputs.chunks(BATCH) {
            send(batch)?;
        }
        Ok(())
    }
}

fn send(batch: &[INPUT]) -> Result<()> {
    // SAFETY: `batch` is a valid slice of fully initialised INPUT structures.
    let sent = unsafe {
        SendInput(
            batch.len() as u32,
            batch.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        )
    };
    if sent as usize == batch.len() {
        return Ok(());
    }
    let os = std::io::Error::last_os_error();
    Err(Error::Other(format!(
        "Windows accepted only {sent} of {} keystrokes ({os}). A window running as administrator \
         ignores input from a normal program: run Vanuku Dictate as administrator to type into it",
        batch.len()
    )))
}

fn key_event(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

/// The press and the release of one stroke.
fn events_for(stroke: Stroke) -> [INPUT; 2] {
    match stroke {
        Stroke::Unit(unit) => [
            key_event(0, unit, KEYEVENTF_UNICODE),
            key_event(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP),
        ],
        Stroke::Enter => [
            key_event(VK_RETURN, 0, 0),
            key_event(VK_RETURN, 0, KEYEVENTF_KEYUP),
        ],
        Stroke::Tab => [
            key_event(VK_TAB, 0, 0),
            key_event(VK_TAB, 0, KEYEVENTF_KEYUP),
        ],
    }
}

fn wait_for_modifiers_up(limit: Duration) {
    let started = Instant::now();
    while any_modifier_down() && started.elapsed() < limit {
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn any_modifier_down() -> bool {
    [VK_CONTROL, VK_MENU, VK_SHIFT, VK_LWIN, VK_RWIN]
        .iter()
        // SAFETY: GetAsyncKeyState has no preconditions. The high bit is set while the key is down.
        .any(|vk| unsafe { GetAsyncKeyState(i32::from(*vk)) } < 0)
}
