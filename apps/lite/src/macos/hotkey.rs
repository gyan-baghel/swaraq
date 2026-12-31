//! The keyboard event tap: sees every key press, release and modifier change system-wide, hands
//! them to the [`Translator`], reports chords as events and, when it can, drops the chord's key.

use crate::error::{Error, Result};
use crate::macos_pure::{Kind, Translator};
use crate::platform::{Event, Hotkey, KeyEvent};
use crate::triggers::{Phase, Trigger};
use core_foundation::base::TCFType;
use core_foundation::runloop::{CFRunLoop, kCFRunLoopCommonModes};
use core_graphics::event::{
    CGEventTap, CGEventTapLocation, CGEventTapOptions, CGEventTapPlacement, CGEventType,
    CallbackResult, EventField,
};
use std::ffi::c_void;
use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};
use std::sync::mpsc::{self, Sender};
use std::time::{Duration, Instant};

/// Stamped on the key events we type ourselves (`EVENT_SOURCE_USER_DATA`), so the tap ignores them.
pub const OWN_EVENT: i64 = 0x5357_5251; // "SWRQ"

/// What the tap can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// It can drop the shortcut's key, so the application never sees it (needs Accessibility).
    Active,
    /// It only watches (needs Input Monitoring); the application also receives the shortcut's key.
    ListenOnly,
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapEnable(tap: *mut c_void, enable: bool);
}

/// The tap's Mach port, so the callback can switch the tap back on after macOS turns it off.
static TAP_PORT: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

fn make_tap(
    options: CGEventTapOptions,
    translator: std::sync::Arc<Mutex<Translator>>,
    events: Sender<Event>,
) -> std::result::Result<CGEventTap<'static>, ()> {
    CGEventTap::new(
        CGEventTapLocation::HID,
        CGEventTapPlacement::HeadInsertEventTap,
        options,
        vec![
            CGEventType::KeyDown,
            CGEventType::KeyUp,
            CGEventType::FlagsChanged,
        ],
        move |_proxy, kind, event| {
            let kind = match kind {
                CGEventType::KeyDown => Kind::KeyDown,
                CGEventType::KeyUp => Kind::KeyUp,
                CGEventType::FlagsChanged => Kind::FlagsChanged,
                CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
                    // macOS switches a tap off when its callback is too slow or on its own whim.
                    let port = TAP_PORT.load(Ordering::SeqCst);
                    if !port.is_null() {
                        // SAFETY: the port belongs to the tap, which lives as long as this thread.
                        unsafe { CGEventTapEnable(port, true) };
                    }
                    return CallbackResult::Keep;
                }
                _ => return CallbackResult::Keep,
            };
            if event.get_integer_value_field(EventField::EVENT_SOURCE_USER_DATA) == OWN_EVENT {
                return CallbackResult::Keep;
            }
            let keycode = event.get_integer_value_field(EventField::KEYBOARD_EVENT_KEYCODE) as u16;
            let flags = event.get_flags().bits();
            let Ok(mut translator) = translator.lock() else {
                return CallbackResult::Keep;
            };
            let verdict = translator.on_event(kind, keycode, flags);
            drop(translator);
            for (hotkey, phase) in verdict.events {
                let now = Instant::now();
                let key = match phase {
                    Phase::Activated => KeyEvent::Activated(now),
                    Phase::Deactivated => KeyEvent::Deactivated(now),
                };
                let _ = events.send(Event::Key(hotkey, key));
            }
            // Ignored by macOS for a listen-only tap.
            if verdict.swallow {
                CallbackResult::Drop
            } else {
                CallbackResult::Keep
            }
        },
    )
}

/// Install the tap on its own thread, which then runs the run loop the tap needs. Returns once the
/// tap is in place, or why it could not be.
pub fn install(bindings: Vec<(Hotkey, Trigger)>, events: Sender<Event>) -> Result<Mode> {
    let translator = std::sync::Arc::new(Mutex::new(Translator::new(bindings)));
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<Mode, String>>();
    std::thread::Builder::new()
        .name("event-tap".into())
        .spawn(move || {
            // An active tap first; without Accessibility macOS refuses it, and a listen-only tap
            // (Input Monitoring) still lets dictation work.
            let (tap, mode) = match make_tap(
                CGEventTapOptions::Default,
                translator.clone(),
                events.clone(),
            ) {
                Ok(tap) => (tap, Mode::Active),
                Err(()) => match make_tap(CGEventTapOptions::ListenOnly, translator, events) {
                    Ok(tap) => (tap, Mode::ListenOnly),
                    Err(()) => {
                        let _ = ready_tx.send(Err(
                            "macOS refused to create the keyboard event tap".to_owned(),
                        ));
                        return;
                    }
                },
            };
            let Ok(source) = tap.mach_port().create_runloop_source(0) else {
                let _ = ready_tx.send(Err("could not create the run loop source".to_owned()));
                return;
            };
            TAP_PORT.store(
                tap.mach_port().as_concrete_TypeRef().cast(),
                Ordering::SeqCst,
            );
            // SAFETY: `kCFRunLoopCommonModes` is a constant exported by Core Foundation.
            CFRunLoop::get_current().add_source(&source, unsafe { kCFRunLoopCommonModes });
            tap.enable();
            let _ = ready_tx.send(Ok(mode));
            CFRunLoop::run_current();
            // Only reached if the run loop is stopped; the tap goes away with `tap`.
            TAP_PORT.store(std::ptr::null_mut(), Ordering::SeqCst);
        })
        .map_err(|e| Error::io("starting the keyboard event tap thread", e))?;
    match ready_rx.recv_timeout(Duration::from_secs(5)) {
        Ok(Ok(mode)) => Ok(mode),
        Ok(Err(e)) => Err(Error::Other(format!(
            "{e}. Allow Vanuku Dictate in {}",
            super::permissions::SETTINGS_HINT
        ))),
        Err(_) => Err(Error::Other(
            "the keyboard event tap did not start within 5 seconds".into(),
        )),
    }
}
