//! Check that native capture works on this machine.
//!
//! Opens the default microphone for a few seconds and reports what arrives:
//! block count, total duration and peak level. Verifies the cpal → downmix →
//! resample path end to end against real hardware, without needing the GUI.
//!
//! ```text
//! cargo run --example capture_probe            # 3 seconds, default device
//! cargo run --example capture_probe -- 5       # 5 seconds
//! ```

use std::sync::mpsc;
use std::time::{Duration, Instant};

// Pull in the crate's own audio stack rather than reimplementing it, so this
// exercises the same code the app runs.
use desktop_lib::audio::{input_devices, Capture};

fn main() {
    let seconds: u64 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(3);

    println!("input devices:");
    for name in input_devices() {
        println!("  - {name}");
    }
    println!();

    let (tx, rx) = mpsc::channel();
    let capture = Capture::new();
    if let Err(e) = capture.start(
        None,
        Box::new(move |block| {
            let _ = tx.send((block.samples.len(), block.rms));
        }),
    ) {
        eprintln!("could not start capture: {e}");
        std::process::exit(1);
    }

    println!("recording {seconds}s from the default device — make some noise…");
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let (mut blocks, mut samples, mut peak) = (0usize, 0usize, 0f32);
    while Instant::now() < deadline {
        if let Ok((len, rms)) = rx.recv_timeout(Duration::from_millis(250)) {
            blocks += 1;
            samples += len;
            peak = peak.max(rms);
        }
    }
    capture.stop();
    // Give the flush on stop a moment to arrive.
    while let Ok((len, _)) = rx.recv_timeout(Duration::from_millis(300)) {
        blocks += 1;
        samples += len;
    }

    let captured = samples as f64 / 16_000.0;
    println!("\nblocks   {blocks}");
    println!("samples  {samples} ({captured:.2}s at 16 kHz)");
    println!("peak rms {peak:.4}");

    if blocks == 0 {
        eprintln!("\nFAIL: no audio arrived — the device did not open or produced nothing.");
        std::process::exit(1);
    }
    // Allow generous slack: the first block takes a moment and the resampler
    // holds one internally until the flush.
    let expected = seconds as f64;
    if captured < expected * 0.5 {
        eprintln!("\nFAIL: captured {captured:.2}s but expected roughly {expected:.0}s.");
        std::process::exit(1);
    }
    if peak == 0.0 {
        println!("\nNote: pure silence. Capture works, but the mic heard nothing.");
    }
    println!("\nOK: capture and resampling are working.");
}
