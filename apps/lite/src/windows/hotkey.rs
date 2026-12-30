//! The keyboard hook: sees every key press and release system-wide, hands them to the
//! [`ChordTracker`], reports chords as events and swallows the chord's main key.

use crate::error::{Error, Result};
use crate::platform::{Event, Hotkey, KeyEvent};
use crate::triggers::{ChordTracker, Phase, Trigger};
use std::sync::Mutex;
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetMessageW, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_INJECTED, MSG,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP,
    WM_SYSKEYDOWN, WM_SYSKEYUP,
};

struct Hook {
    tracker: ChordTracker,
    events: Sender<Event>,
}

/// The hook procedure has no user-data pointer, so its state has to be global.
static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

unsafe extern "system" fn hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: for HC_ACTION with WH_KEYBOARD_LL, `lparam` points to a KBDLLHOOKSTRUCT that
        // stays valid for the duration of this call.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        // Keys we typed ourselves (and other programs' injected keys) are not the user's.
        let injected = info.flags & LLKHF_INJECTED != 0;
        let message = wparam as u32;
        let down = message == WM_KEYDOWN || message == WM_SYSKEYDOWN;
        let up = message == WM_KEYUP || message == WM_SYSKEYUP;
        if !injected && (down || up) {
            if let Ok(mut guard) = HOOK.try_lock() {
                if let Some(hook) = guard.as_mut() {
                    let outcome = hook.tracker.on_key(info.vkCode, down);
                    for (hotkey, phase) in outcome.events {
                        let now = Instant::now();
                        let event = match phase {
                            Phase::Activated => KeyEvent::Activated(now),
                            Phase::Deactivated => KeyEvent::Deactivated(now),
                        };
                        let _ = hook.events.send(Event::Key(hotkey, event));
                    }
                    if outcome.swallow {
                        return 1;
                    }
                }
            }
        }
    }
    // SAFETY: passing the hook's own arguments on, as the API requires.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// Install the hook on its own thread, which then runs the message loop the hook needs. Returns
/// once the hook is in place, or why it could not be.
pub fn install(bindings: Vec<(Hotkey, Trigger)>, events: Sender<Event>) -> Result<()> {
    *HOOK.lock().map_err(|_| poisoned())? = Some(Hook {
        tracker: ChordTracker::new(bindings),
        events,
    });
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<(), String>>();
    std::thread::Builder::new()
        .name("keyboard-hook".into())
        .spawn(move || {
            // SAFETY: plain Win32 calls with valid arguments; the hook is removed on this thread.
            unsafe {
                let module = GetModuleHandleW(std::ptr::null());
                let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0);
                if hook.is_null() {
                    let error = std::io::Error::last_os_error();
                    let _ = ready_tx.send(Err(error.to_string()));
                    return;
                }
                let _ = ready_tx.send(Ok(()));
                let mut message: MSG = std::mem::zeroed();
                while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
                UnhookWindowsHookEx(hook);
            }
        })
        .map_err(|e| Error::io("starting the keyboard hook thread", e))?;
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(Error::Other(format!(
            "could not install the keyboard hook: {e}"
        ))),
        Err(_) => Err(Error::Other(
            "the keyboard hook did not start within 5 seconds".into(),
        )),
    }
}

/// For `doctor`: can a keyboard hook be installed at all? Installs one and removes it again.
pub fn hook_installable() -> std::result::Result<(), String> {
    // SAFETY: plain Win32 calls with valid arguments.
    unsafe {
        let module = GetModuleHandleW(std::ptr::null());
        let hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook_proc), module, 0);
        if hook.is_null() {
            return Err(std::io::Error::last_os_error().to_string());
        }
        UnhookWindowsHookEx(hook);
    }
    Ok(())
}

fn poisoned() -> Error {
    Error::Other("keyboard hook state is poisoned".into())
}
