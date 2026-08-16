//! Check uinput access, and optionally type into the focused window.
//!
//! This is the go/no-go for making uinput the default insertion backend — the
//! same bar AT-SPI failed when it turned out Chromium exposes no editable
//! widgets.
//!
//! ```text
//! cargo run --example uinput_probe                  # report status only
//! cargo run --example uinput_probe -- --setup       # grant access (polkit prompt)
//! cargo run --example uinput_probe -- "hello there" # focus a field, then type
//! ```

use desktop_lib::insertion::{setup, uinput, InsertMethod, TextInsertionBackend};

fn main() {
    let arg = std::env::args().nth(1);

    if arg.as_deref() == Some("--setup") {
        println!("requesting input access (a password prompt should appear)…\n");
        match setup::grant_access() {
            Ok(status) => println!("granted.\n{}", render(&status)),
            Err(e) => {
                eprintln!("FAILED: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let status = setup::status();
    println!("{}", render(&status));

    let Some(text) = arg else {
        if !status.ready {
            println!("\nRun with --setup to grant access.");
        } else {
            println!("\nPass text as an argument to type it into the focused window.");
        }
        return;
    };

    if !status.ready {
        eprintln!("\nCannot type: input access has not been granted. Run with --setup.");
        std::process::exit(1);
    }
    if !uinput::can_type(&text) {
        let c = uinput::first_unmappable(&text).unwrap_or('?');
        eprintln!("\n{c:?} cannot be typed as a keystroke; the app would use the clipboard.");
        std::process::exit(1);
    }

    println!("\ntyping in 4s — focus a text field now…");
    std::thread::sleep(std::time::Duration::from_secs(4));

    // Go through the real backend so this exercises the shipping code path.
    let backend = uinput::UinputBackend::new();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    match runtime.block_on(backend.insert(&text, InsertMethod::Type)) {
        Ok(()) => println!("sent {} characters", text.chars().count()),
        Err(e) => {
            eprintln!("typing FAILED: {e}");
            std::process::exit(1);
        }
    }
}

fn render(s: &setup::UinputStatus) -> String {
    let tick = |b: bool| if b { "yes" } else { "NO " };
    format!(
        "uinput module loaded : {}\n\
         /dev/uinput present  : {}\n\
         writable by us       : {}\n\
         keyboard layout      : {} ({})\n\
         ready                : {}\n\
         \n{}",
        tick(s.module_loaded),
        tick(s.device_present),
        tick(s.writable),
        s.layout.as_deref().unwrap_or("unknown"),
        if s.layout_supported {
            "supported"
        } else {
            "not mapped — would use the clipboard"
        },
        tick(s.ready),
        s.detail
    )
}
