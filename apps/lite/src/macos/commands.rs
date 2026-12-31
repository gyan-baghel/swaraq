//! The commands that only make sense with a desktop: `run`, `setup`, `doctor`, `insert-test`, plus
//! `start`, `stop` and `autostart`. The macOS counterpart of `app.rs` and `windows/commands.rs`.

use super::{autostart, insert, permissions};
use crate::asr::catalog::{self, Pack};
use crate::asr::install;
use crate::asr::source::{DiskSource, ModelSource};
use crate::cli::{install_pack, mib};
use crate::config::{self, Config, Overrides, PasteKey};
use crate::daemon;
use crate::error::{Error, Result};
use crate::paths;
use crate::platform::{Hotkey, Inserter};
use crate::state::{self, State};
use std::io::{BufRead, IsTerminal, Write};
use std::time::Duration;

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
///
/// With the status-bar icon on, the main thread runs AppKit (it must) and the daemon runs on a
/// worker thread that ends the process when the daemon finishes. Without the icon the daemon runs
/// right here.
pub fn run(overrides: Overrides<'_>) -> Result<()> {
    crate::logging::log_to_file_if_headless();
    // Held until the process ends.
    let _single = crate::instance::acquire()?;
    let config = load_config(overrides)?;
    let pack = pack_of(&config)?;
    let start_language = state::start_language(
        &config,
        pack,
        &State::load(&state::state_path()?),
        overrides.language.is_some(),
    )?;
    let input = match DiskSource::new(paths::models_dir()?).open(pack.id) {
        Ok(input) => input,
        Err(e @ Error::NotInstalled(_)) => {
            if config.notifications {
                super::notify::show(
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

    if !permissions::accessibility_granted() {
        log::warn!(
            "Accessibility is not granted: typing will fail, and the shortcut keys will also reach \
             the focused application. Allow it in {}",
            permissions::SETTINGS_HINT
        );
    }
    let (session, tray) = super::prepare(&config, pack, start_language)?;
    for (hotkey, trigger) in &session.triggers {
        log::info!("{hotkey:?}: {trigger}");
    }
    let remember_language = overrides.language.is_none();
    let work = move || {
        daemon::run(
            &config,
            daemon::Start {
                pack,
                input,
                language: start_language,
                remember_language,
            },
            session,
        )
    };
    match tray {
        None => work(),
        Some(tray) => {
            std::thread::Builder::new()
                .name("daemon".into())
                .spawn(move || {
                    let result = work();
                    if let Err(e) = &result {
                        log::error!("{e}");
                        eprintln!("error: {e}");
                    }
                    // The AppKit loop on the main thread never ends by itself.
                    std::process::exit(i32::from(result.is_err()));
                })
                .map_err(|e| Error::io("starting the daemon thread", e))?;
            tray.run()
        }
    }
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

/// Open the microphone for a moment, which is what makes macOS ask for the permission.
fn probe_microphone() -> std::result::Result<(), String> {
    let capture = crate::audio::capture::Capture::start(None, 1).map_err(|e| e.to_string())?;
    std::thread::sleep(Duration::from_millis(500));
    let recording = capture.stop();
    if recording.samples.is_empty() {
        Err("opened, but no audio arrived: the permission may be denied".into())
    } else {
        Ok(())
    }
}

/// Everything needed once: settings, model, login item, permissions. `pack` is the `--pack` option:
/// it is written into new settings, and installed and checked either way.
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
        eprintln!("1/4 settings: wrote {}", config_file.display());
    } else {
        eprintln!("1/4 settings: {} (kept)", config_file.display());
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
        eprintln!("2/4 language pack: {} is installed", pack.id);
    } else if confirm(
        &format!(
            "2/4 language pack: download {} ({}) from Hugging Face?",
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

    let autostart_now = match autostart_flag {
        Some(choice) => choice,
        None => confirm(
            "3/4 start Vanuku Dictate when you log in?",
            true,
            assume_yes,
        ),
    };
    let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
    autostart::set(autostart_now, &exe)?;
    eprintln!(
        "3/4 start at login: {}",
        if autostart_now { "on" } else { "off" }
    );

    eprintln!(
        "4/4 permissions: macOS asks for each one once; allow them in {}",
        permissions::SETTINGS_HINT
    );
    let accessibility = permissions::request_accessibility();
    let monitoring = permissions::request_input_monitoring();
    let microphone = probe_microphone();
    let yes_no = |ok: bool| if ok { "granted" } else { "NOT granted yet" };
    eprintln!(
        "  Accessibility (typing text):     {}",
        yes_no(accessibility)
    );
    eprintln!("  Input Monitoring (the shortcut): {}", yes_no(monitoring));
    match &microphone {
        Ok(()) => eprintln!("  Microphone:                      granted"),
        Err(e) => eprintln!("  Microphone:                      NOT working yet ({e})"),
    }
    if !(accessibility && monitoring && microphone.is_ok()) {
        eprintln!(
            "  Tick Vanuku Dictate (or the terminal you ran this in) in the missing list, then run \
             `vanuku-dictate doctor`. A permission granted just now may need Vanuku Dictate restarted."
        );
    }

    eprintln!("\nShortcuts:");
    for (hotkey, label) in [
        (Hotkey::Talk, "hold to dictate"),
        (Hotkey::TalkTerminal, "hold to dictate into a terminal"),
        (Hotkey::Cancel, "cancel"),
        (Hotkey::NextLanguage, "next language"),
    ] {
        if let Some((_, trigger)) = super::bindings(&config)?.iter().find(|(h, _)| *h == hotkey) {
            eprintln!(
                "  {label}: {}  (Win means Command, Alt means Option)",
                trigger.describe()
            );
        }
    }
    eprintln!(
        "Start it with `vanuku-dictate start` (or `run`). Settings: {}",
        config_file.display()
    );
    Ok(())
}

/// `vanuku-dictate autostart on|off`: start at login without running the whole setup again.
pub fn set_autostart(enabled: bool) -> Result<()> {
    let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
    autostart::set(enabled, &exe)?;
    if enabled {
        eprintln!(
            "Vanuku Dictate will start when you log in ({}).",
            autostart::plist_path()?.display()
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

/// Type a sample sentence into whatever has focus after a countdown, to check insertion alone.
pub fn insert_test(config: &Config, text: Option<&str>, seconds: u64) -> Result<()> {
    if !permissions::request_accessibility() {
        eprintln!(
            "Accessibility is not granted yet: allow Vanuku Dictate (or this terminal) in {}, then try again.",
            permissions::SETTINGS_HINT
        );
    }
    eprintln!("Click into a text field now. Typing in:");
    for left in (1..=seconds).rev() {
        eprintln!("  {left}…");
        std::thread::sleep(Duration::from_secs(1));
    }
    insert::CgInserter.paste(
        text.unwrap_or(SAMPLE_TEXT),
        Duration::from_millis(config.paste_delay_ms),
        PasteKey::CtrlV,
        false,
    )?;
    eprintln!("Typed. If nothing appeared, Accessibility is probably not granted (see `doctor`).");
    Ok(())
}

// -------------------------------------------------------------- doctor

pub fn doctor(pack: Option<&str>) -> Result<()> {
    let mut problems = 0;
    let mut check = |good: bool, label: &str, detail: String| {
        if !good {
            problems += 1;
        }
        println!("[{}] {label}: {detail}", if good { "ok  " } else { "FAIL" });
    };

    let config_file = config::config_path()?;
    let config = match Config::load(&config_file) {
        Ok(c) => {
            let c = match c.with_overrides(Overrides {
                pack,
                language: None,
            }) {
                Ok(c) => c,
                Err(e) => {
                    check(false, "settings", e.to_string());
                    Config::default()
                }
            };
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
            c
        }
        Err(e) => {
            check(false, "settings", e.to_string());
            Config::default()
        }
    };

    match super::bindings(&config) {
        Ok(list) => check(
            true,
            "shortcuts",
            list.iter()
                .map(|(h, t)| format!("{h:?} = {}", t.describe()))
                .collect::<Vec<_>>()
                .join(", "),
        ),
        Err(e) => check(false, "shortcuts", e.to_string()),
    }

    let pack = pack_of(&config)?;
    let installed = install::is_installed(&paths::models_dir()?, pack);
    check(
        installed,
        "language pack",
        format!(
            "{} ({}) {}",
            pack.id,
            pack.label,
            if installed {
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

    let hint = format!("allow it in {}", permissions::SETTINGS_HINT);
    let accessibility = permissions::accessibility_granted();
    check(
        accessibility,
        "Accessibility",
        if accessibility {
            "granted (typing works, shortcut keys are not passed on)".into()
        } else {
            format!("not granted: {hint}")
        },
    );
    let monitoring = permissions::input_monitoring_granted();
    check(
        monitoring || accessibility,
        "Input Monitoring",
        if monitoring {
            "granted".into()
        } else if accessibility {
            "not granted (not needed while Accessibility is granted)".into()
        } else {
            format!("not granted: {hint}")
        },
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
    println!(
        "[info] microphone permission: asked for the first time the microphone opens (`setup` does \
         that); check {}",
        permissions::SETTINGS_HINT
    );

    println!(
        "[info] running now: {}",
        crate::instance::running_pid().map_or("no".to_owned(), |p| format!("yes (process {p})"))
    );
    if let Some(log) = crate::logging::file_path() {
        println!(
            "[info] log file (used when there is no terminal): {}",
            log.display()
        );
    }
    println!(
        "[info] start at login: {}",
        if autostart::enabled() { "on" } else { "off" }
    );

    if problems == 0 {
        println!("\nEverything looks fine.");
        Ok(())
    } else {
        Err(Error::Other(format!("{problems} problem(s) found")))
    }
}
