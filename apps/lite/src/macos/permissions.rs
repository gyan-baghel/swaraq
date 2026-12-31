//! The three permissions dictation needs, and how to ask for them.
//!
//! macOS shows its own dialog the first time a program asks, and later only lists the program in
//! System Settings > Privacy & Security, where the user ticks it. A permission is tied to the
//! program that asked: when Vanuku Dictate is started from a terminal, macOS may attribute it to the
//! terminal application instead, which is why the `.app` bundle in `packaging/macos` exists.

use core_foundation::base::TCFType;
use core_foundation::boolean::CFBoolean;
use core_foundation::dictionary::CFDictionary;
use core_foundation::string::CFString;
use std::ffi::c_void;

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: *const c_void) -> bool;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
}

/// Accessibility: needed to type text and to keep the shortcut key from reaching the application.
pub fn accessibility_granted() -> bool {
    // SAFETY: no arguments, no preconditions.
    unsafe { AXIsProcessTrusted() }
}

/// Ask for Accessibility: macOS shows its dialog (once) and lists the program in the settings.
pub fn request_accessibility() -> bool {
    // `kAXTrustedCheckOptionPrompt` is this string; using the literal avoids linking the constant.
    let options = CFDictionary::from_CFType_pairs(&[(
        CFString::from_static_string("AXTrustedCheckOptionPrompt"),
        CFBoolean::true_value(),
    )]);
    // SAFETY: `options` is a valid CFDictionary that outlives the call.
    unsafe { AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef().cast()) }
}

/// Input Monitoring: needed to see the keys at all.
pub fn input_monitoring_granted() -> bool {
    // SAFETY: no arguments, no preconditions.
    unsafe { CGPreflightListenEventAccess() }
}

/// Ask for Input Monitoring (macOS 10.15 or later).
pub fn request_input_monitoring() -> bool {
    // SAFETY: no arguments, no preconditions.
    unsafe { CGRequestListenEventAccess() }
}

/// Where to grant them, for messages.
pub const SETTINGS_HINT: &str = "System Settings > Privacy & Security > Accessibility, Input \
                                 Monitoring and Microphone";
