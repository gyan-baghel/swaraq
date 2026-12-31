//! The dictation daemon and the commands around it: `run`, `setup`, `doctor`, `insert-test`.
//!
//! One thread per concern, joined by channels (docs/Architecture.md, "Threading model"):
//!
//! * the **main thread** reads shortcut events, turns them into start and stop, and owns the
//!   microphone (a cpal stream must stay on the thread that made it);
//! * the **worker thread** owns the speech model, decodes each recording and pastes the result, one
//!   at a time. A new recording can start while the previous one is still being decoded.
//! * the portal layer has its own small threads for signals.

use crate::asr::catalog::{self, Pack};
use crate::asr::install;
use crate::asr::source::{DiskSource, ModelSource};
use crate::cli::{install_pack, mib};
use crate::config::{self, Config, Overrides};
use crate::error::{Error, Result};
use crate::linux::shortcuts;
use crate::linux::typist::{self, Typist};
use crate::linux::{APP_ID, desktop, notify, portal, settings};
use crate::paths;
use crate::platform::{Event, Hotkey};
use crate::state::{self, State};
use crate::{daemon, linux};
use std::io::{BufRead, IsTerminal, Write};
use std::time::Duration;

/// How long to wait for the user to answer a permission dialog.
const DIALOG_WAIT: Duration = Duration::from_secs(300);

const SAMPLE_TEXT: &str = "नमस्ते, यह वनुकु डिक्टेट का परीक्षण है।";

fn pack_of(config: &Config) -> Result<&'static Pack> {
    catalog::find(&config.pack).ok_or_else(|| Error::UnknownPack(config.pack.clone()))
}

/// Load the settings, applying a `--pack` and a `--language` given on the command line.
pub fn load_config(overrides: Overrides<'_>) -> Result<Config> {
    Config::load(&config::config_path()?)?.with_overrides(overrides)
}

// ----------------------------------------------------------------- run

/// Run the daemon. `--pack` wins over the settings file. `--language` wins over everything and is
/// not remembered; otherwise the language last chosen from the tray or the shortcut in this pack
/// wins over the settings file.
pub fn run(overrides: Overrides<'_>) -> Result<()> {
    crate::logging::log_to_file_if_headless();
    // Held until the daemon ends.
    let _single = crate::instance::acquire()?;
    let config = load_config(overrides)?;
    let pack = pack_of(&config)?;
    let models_dir = paths::models_dir()?;

    let start_language = state::start_language(
        &config,
        pack,
        &State::load(&state::state_path()?),
        overrides.language.is_some(),
    )?;

    let input = match DiskSource::new(models_dir).open(pack.id) {
        Ok(input) => input,
        Err(e @ Error::NotInstalled(_)) => {
            if config.notifications
                && let Ok(conn) = portal::connect(APP_ID)
            {
                notify::show(
                    &conn,
                    "Vanuku Dictate needs a language pack",
                    &format!(
                        "Run `vanuku-dictate models install {}` in a terminal.",
                        pack.id
                    ),
                );
            }
            return Err(e);
        }
        Err(e) => return Err(e),
    };

    log::info!(
        "asking the desktop for the hotkeys and keyboard access (a dialog appears the first time)"
    );
    let session = linux::start(&config, pack, start_language, DIALOG_WAIT)?;
    for (hotkey, trigger) in &session.triggers {
        log::info!("{hotkey:?}: {trigger}");
    }
    daemon::run(
        &config,
        daemon::Start {
            pack,
            input,
            language: start_language,
            remember_language: overrides.language.is_none(),
        },
        session,
    )
}

// --------------------------------------------------------------- setup

/// Ask a yes/no question. `--yes` accepts the default-yes questions. Without a terminal and without
/// `--yes` nothing is assumed: the answer is no, so a script never changes the system unasked.
fn confirm(question: &str, default_yes: bool, assume_yes: bool) -> bool {
    if assume_yes {
        return true;
    }
    if !std::io::stdin().is_terminal() {
        return false;
    }
    eprint!(
        "{question} {} ",
        if default_yes { "[Y/n]" } else { "[y/N]" }
    );
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line).is_err() {
        return default_yes;
    }
    match line.trim().to_lowercase().as_str() {
        "" => default_yes,
        "y" | "yes" => true,
        _ => false,
    }
}

/// Everything needed once: settings, model, desktop entry, autostart, permissions. `pack` is the
/// `--pack` option: it is written into new settings, and installed and checked either way.
pub fn setup(assume_yes: bool, autostart_flag: Option<bool>, pack: Option<&str>) -> Result<()> {
    let config_file = config::config_path()?;
    if !config_file.exists() {
        if let Some(dir) = config_file.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;
        }
        let wanted = catalog::find(pack.unwrap_or(catalog::DEFAULT_PACK))
            .ok_or_else(|| Error::UnknownPack(pack.unwrap_or_default().to_owned()))?;
        std::fs::write(&config_file, config::default_file_for(wanted))
            .map_err(|e| Error::io(format!("writing {}", config_file.display()), e))?;
        eprintln!("1/5 settings: wrote {}", config_file.display());
    } else {
        eprintln!("1/5 settings: {} (kept)", config_file.display());
    }
    let saved = Config::load(&config_file)?;
    let config = saved.clone().with_overrides(Overrides {
        pack,
        language: None,
    })?;
    let pack = pack_of(&config)?;
    if config.pack != saved.pack {
        eprintln!(
            "     Your settings use `{}`. To use `{}` every time, set pack = \"{}\" in {}; \
             `vanuku-dictate run --pack {}` uses it just once.",
            saved.pack,
            pack.id,
            pack.id,
            config_file.display(),
            pack.id
        );
    }

    let models_dir = paths::models_dir()?;
    if install::is_installed(&models_dir, pack) {
        eprintln!("2/5 language pack: {} is installed", pack.id);
    } else if confirm(
        &format!(
            "2/5 language pack: download {} ({}) from Hugging Face?",
            pack.label,
            mib(pack.download_bytes())
        ),
        true,
        assume_yes,
    ) {
        install_pack(&models_dir, pack)?;
    } else {
        return Err(Error::Other(
            "a language pack is needed; run `vanuku-dictate setup` again to download it".into(),
        ));
    }

    let entry = desktop::install_entry()?;
    eprintln!("3/5 desktop entry: {}", entry.display());

    let autostart = match autostart_flag {
        Some(choice) => choice,
        None => confirm(
            "4/5 start Vanuku Dictate when you log in?",
            true,
            assume_yes,
        ),
    };
    desktop::set_autostart(autostart)?;
    eprintln!(
        "4/5 start at login: {}",
        if autostart { "on" } else { "off" }
    );

    eprintln!(
        "5/5 permissions: your desktop will ask to allow the shortcuts and to allow pasting text. \
         Approve them; it asks only once."
    );
    let conn = portal::connect(APP_ID)?;
    let (tx, _unused) = std::sync::mpsc::channel::<Event>();
    let (granted, _session) = shortcuts::bind(&conn, &linux::bindings(&config), DIALOG_WAIT, tx)?;
    Typist::open(&conn, &typist::token_file()?, DIALOG_WAIT)?;
    eprintln!("\nAll set. Shortcuts:");
    for (hotkey, label) in [
        (Hotkey::Talk, "hold to dictate"),
        (Hotkey::TalkTerminal, "hold to dictate into a terminal"),
        (Hotkey::Cancel, "cancel"),
        (Hotkey::NextLanguage, "next language"),
    ] {
        if let Some(trigger) = granted.get(&hotkey) {
            eprintln!("  {label}: {trigger}");
        }
    }
    eprintln!("Start it with `vanuku-dictate run` (it starts by itself at login if you said yes).");
    eprintln!(
        "Hold the shortcut, speak, let go. Settings: {}",
        config_file.display()
    );
    Ok(())
}

/// `vanuku-dictate autostart on|off`: start at login without running the whole setup again.
pub fn autostart(enabled: bool) -> Result<()> {
    desktop::install_entry()?;
    desktop::set_autostart(enabled)?;
    if enabled {
        eprintln!(
            "Vanuku Dictate will start when you log in ({}).",
            desktop::autostart_path()?.display()
        );
    } else {
        eprintln!("Vanuku Dictate will no longer start when you log in.");
    }
    Ok(())
}

/// `vanuku-dictate start`: run the daemon in the background. `options` are passed on to `run`.
pub fn start(options: &[String]) -> Result<()> {
    let pid = crate::instance::start_detached(options)?;
    eprintln!(
        "Vanuku Dictate is running in the background (process {pid}). `vanuku-dictate stop` ends it."
    );
    Ok(())
}

/// `vanuku-dictate stop`: end the running daemon.
pub fn stop() -> Result<()> {
    let pid = crate::instance::stop()?;
    eprintln!("Stopped Vanuku Dictate (process {pid}).");
    Ok(())
}

// --------------------------------------------------------- insert-test

/// Paste a sample sentence into whatever has focus after a countdown, to check insertion alone.
pub fn insert_test(config: &Config, text: Option<&str>, seconds: u64) -> Result<()> {
    let conn = portal::connect(APP_ID)?;
    eprintln!("Preparing keyboard access (a dialog appears the first time)…");
    let typist = Typist::open(&conn, &typist::token_file()?, DIALOG_WAIT)?;
    eprintln!("Click into a text field now. Pasting in:");
    for left in (1..=seconds).rev() {
        eprintln!("  {left}…");
        std::thread::sleep(Duration::from_secs(1));
    }
    typist.paste(
        text.unwrap_or(SAMPLE_TEXT),
        Duration::from_millis(config.paste_delay_ms),
        config.paste,
        config.restore_clipboard,
    )?;
    eprintln!(
        "Pasted. If nothing appeared, try paste = \"ctrl+shift+v\" (terminals) in your settings."
    );
    Ok(())
}

// -------------------------------------------------------------- doctor

pub fn doctor(pack: Option<&str>) -> Result<()> {
    let ok = |good: bool| if good { "ok  " } else { "FAIL" };
    let mut problems = 0;
    let mut check = |good: bool, label: &str, detail: String| {
        if !good {
            problems += 1;
        }
        println!("[{}] {label}: {detail}", ok(good));
    };

    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let desktop_name = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    check(
        session == "wayland" || session == "x11",
        "session",
        format!("{session} on {desktop_name} (tested only on GNOME Wayland)"),
    );

    let config_file = config::config_path()?;
    let config = match Config::load(&config_file) {
        Ok(c) => {
            let (c, applied) = match c.with_overrides(Overrides {
                pack,
                language: None,
            }) {
                Ok(c) => (c, true),
                Err(e) => {
                    // Say so once; the other checks go on with the defaults.
                    check(false, "settings", e.to_string());
                    (Config::default(), false)
                }
            };
            if applied {
                check(
                    true,
                    "settings",
                    format!(
                        "{} ({})",
                        config_file.display(),
                        if config_file.exists() {
                            "loaded"
                        } else {
                            "not created yet, defaults used"
                        }
                    ),
                );
            }
            c
        }
        Err(e) => {
            check(false, "settings", e.to_string());
            Config::default()
        }
    };

    let pack = pack_of(&config)?;
    let models_dir = paths::models_dir()?;
    check(
        install::is_installed(&models_dir, pack),
        "language pack",
        format!(
            "{} ({}) {}",
            pack.id,
            pack.label,
            if install::is_installed(&models_dir, pack) {
                "installed"
            } else {
                "missing: run `vanuku-dictate models install` (or `vanuku-dictate setup`)"
            }
        ),
    );
    println!(
        "[info] language: {}",
        config.language_code(pack).map_or_else(
            || format!("`{}` is not in the pack", config.language),
            |code| format!(
                "{} ({code}); the pack has {}",
                pack.language_name(code).unwrap_or(code),
                pack.language_codes()
            )
        )
    );
    check(
        desktop::entry_installed(),
        "desktop entry",
        format!(
            "{} {}",
            desktop::entry_path()?.display(),
            if desktop::entry_installed() {
                ""
            } else {
                "missing: run `vanuku-dictate setup`"
            }
        ),
    );
    println!(
        "[info] running now: {}",
        crate::instance::running_pid().map_or("no".to_owned(), |p| format!("yes (process {p})"))
    );
    if let Some(log) = crate::logging::file_path() {
        println!(
            "[info] log file (used when started from the app menu): {}",
            log.display()
        );
    }
    println!(
        "[info] start at login: {}",
        if desktop::autostart_enabled() {
            "on"
        } else {
            "off"
        }
    );
    println!(
        "[info] saved keyboard permission: {}",
        if typist::token_file().is_ok_and(|p| p.is_file()) {
            "yes"
        } else {
            "not yet"
        }
    );

    match portal::connect(APP_ID) {
        Ok(conn) => {
            for (name, iface) in [
                ("hotkey portal", "org.freedesktop.portal.GlobalShortcuts"),
                ("keyboard portal", "org.freedesktop.portal.RemoteDesktop"),
                ("clipboard portal", "org.freedesktop.portal.Clipboard"),
            ] {
                let version = conn
                    .call_method(
                        Some(portal::DEST),
                        portal::PATH,
                        Some("org.freedesktop.DBus.Properties"),
                        "Get",
                        &(iface, "version"),
                    )
                    .ok()
                    .and_then(|m| m.body().deserialize::<zbus::zvariant::OwnedValue>().ok())
                    .and_then(|v| u32::try_from(v).ok());
                check(
                    version.is_some(),
                    name,
                    version.map_or("not offered by this desktop".into(), |v| {
                        format!("version {v}")
                    }),
                );
            }
        }
        Err(e) => check(false, "portals", e.to_string()),
    }
    println!(
        "[info] tray icon host: {}",
        if linux::tray::host_present() {
            "present"
        } else {
            "none (the daemon works without one; GNOME needs the AppIndicator extension to show the icon)"
        }
    );

    match crate::audio::capture::input_devices() {
        Ok(devices) => {
            let default = devices.iter().find(|d| d.is_default).or(devices.first());
            check(
                default.is_some(),
                "microphone",
                default.map_or("none found".into(), |d| d.name.clone()),
            );
        }
        Err(e) => check(false, "microphone", e.to_string()),
    }

    let repeat = settings::key_repeat();
    println!(
        "[info] key repeat: {} (delay {} ms); a release is assumed after {}",
        if repeat.enabled { "on" } else { "off" },
        repeat.delay.as_millis(),
        settings::release_silence(repeat).map_or(
            "never (only the desktop's release signal)".into(),
            |d| format!("{} ms of silence", d.as_millis())
        )
    );

    if problems == 0 {
        println!("\nEverything looks fine.");
        Ok(())
    } else {
        Err(Error::Other(format!("{problems} problem(s) found")))
    }
}
