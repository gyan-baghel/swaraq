//! Probe whether synthetic input works on this machine.
//!
//! Reports which backend enigo selects and whether it can be constructed at
//! all — the usual failure is the Wayland RemoteDesktop portal being denied, or
//! macOS Accessibility not being granted. With an argument, also types that
//! text after a delay so you can check it lands in a real window:
//!
//! ```text
//! cargo run --example inject_probe                 # construct only
//! cargo run --example inject_probe -- "hello"      # focus something, then type
//! ```

use std::time::{Duration, Instant};

use enigo::{Enigo, Keyboard, Settings};

fn main() {
    println!(
        "XDG_SESSION_TYPE = {:?}",
        std::env::var("XDG_SESSION_TYPE").ok()
    );
    println!(
        "WAYLAND_DISPLAY  = {:?}",
        std::env::var("WAYLAND_DISPLAY").ok()
    );
    println!("DISPLAY          = {:?}", std::env::var("DISPLAY").ok());
    println!();

    print!("constructing Enigo… ");
    let started = Instant::now();
    let mut enigo = match Enigo::new(&Settings::default()) {
        Ok(enigo) => {
            println!("ok in {:?}", started.elapsed());
            enigo
        }
        Err(e) => {
            println!("FAILED in {:?}\n  {e}", started.elapsed());
            println!(
                "\nOn Wayland this usually means the RemoteDesktop portal was denied \
                 or never answered. The prompt needs a human to approve it."
            );
            std::process::exit(1);
        }
    };

    let Some(text) = std::env::args().nth(1) else {
        println!("\nConstructed successfully. Pass text as an argument to type it.");
        return;
    };

    println!("\ntyping in 4s — focus a text field now…");
    std::thread::sleep(Duration::from_secs(4));
    match enigo.text(&text) {
        Ok(()) => println!("sent {} chars", text.len()),
        Err(e) => println!("typing FAILED: {e}"),
    }
}
