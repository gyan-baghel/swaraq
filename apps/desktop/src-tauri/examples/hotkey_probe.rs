//! Watch the hold key and report every press and release.
//!
//! Proves the listener before dictation depends on it. Three things to check:
//!
//! 1. holding the key gives exactly **one** press and **one** release — if
//!    autorepeat leaks through you will see a stream of presses instead;
//! 2. the key does nothing else while held (no character, no shortcut);
//! 3. typing with the app's own virtual keyboard produces **no** events — the
//!    feedback loop is the failure mode most likely to be missed.
//!
//! ```text
//! cargo run --example hotkey_probe
//! ```

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use desktop_lib::hotkey::{self, HotkeyEvent};

fn main() {
    if !hotkey::keyboards_readable() {
        eprintln!(
            "No readable keyboard.\n\n\
             /dev/input/event* is root:input by default and logind's uaccess rule covers\n\
             only joysticks, so this needs the one-time grant:\n\n    \
             cargo run --example uinput_probe -- --setup\n"
        );
        std::process::exit(1);
    }

    println!("watching for Right Ctrl — hold it, then release. Ctrl-C to stop.\n");

    let presses = Arc::new(AtomicUsize::new(0));
    let releases = Arc::new(AtomicUsize::new(0));
    let (p, r) = (Arc::clone(&presses), Arc::clone(&releases));
    let started = Instant::now();

    hotkey::listen(move |event| {
        let at = started.elapsed().as_secs_f32();
        match event {
            HotkeyEvent::Pressed => {
                let n = p.fetch_add(1, Ordering::Relaxed) + 1;
                println!("[{at:6.2}s] press   #{n}");
            }
            HotkeyEvent::Released => {
                let n = r.fetch_add(1, Ordering::Relaxed) + 1;
                println!("[{at:6.2}s] release #{n}");
            }
        }
    });

    // The listener runs on its own threads; idle here and summarise on exit.
    loop {
        std::thread::sleep(Duration::from_secs(2));
        let (p, r) = (
            presses.load(Ordering::Relaxed),
            releases.load(Ordering::Relaxed),
        );
        if p > 0 && p == r {
            println!("\n{p} press/release pairs, balanced — autorepeat is being ignored.");
            return;
        }
        if p > r + 1 {
            eprintln!("\nWARNING: {p} presses but only {r} releases — autorepeat is leaking.");
            return;
        }
    }
}
