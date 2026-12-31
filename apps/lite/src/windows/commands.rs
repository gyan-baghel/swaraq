//! The commands that only make sense with a desktop: `run`, `setup`, `doctor`, `insert-test`.
//! The Windows counterpart of `app.rs`.

use super::{autostart, hotkey, insert, tray};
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
use windows_sys::Win32::System::Console::{FreeConsole, GetConsoleProcessList};

const SAMPLE_TEXT: &str = "नमस्ते, यह वनुकु डिक्टेट का परीक्षण है।";

fn pack_of(config: &Config) -> Result<&'static Pack> {
    catalog::find(&config.pack).ok_or_else(|| Error::UnknownPack(config.pack.clone()))
}

/// Load the settings, applying a `--pack` and a `--language` given on the command line.
pub fn load_config(overrides: Overrides<'_>) -> Result<Config> {
    Config::load(&config::config_path()?)?.with_overrides(overrides)
}

/// If this process is the only one on its console, the console was made just for us (a double
/// click, or the login `Run` entry): close it, so no empty window stays open. From a terminal
/// other processes share the console, and the logs stay where the user can see them.
fn close_own_console() {
    let mut processes = [0u32; 2];
    // SAFETY: the buffer is valid for the stated number of entries.
    let count = unsafe { GetConsoleProcessList(processes.as_mut_ptr(), processes.len() as u32) };
    if count == 1 {
        // SAFETY: no preconditions.
        unsafe { FreeConsole() };
    }
}

// ----------------------------------------------------------------- run

/// Run the daemon. `--pack` wins over the settings file. `--language` wins over everything and is
/// not remembered; otherwise the language last chosen from the tray or the shortcut in this pack
/// wins over the settings file.
pub fn run(overrides: Overrides<'_>) -> Result<()> {
    let config = load_config(overrides)?;
    let pack = pack_of(&config)?;
    let start_language = state::start_language(
        &config,
        pack,
        &State::load(&state::state_path()?),
        overrides.language.is_some(),
    )?;
    let input = DiskSource::new(paths::models_dir()?).open(pack.id)?;

    close_own_console();
    let session = super::start(&config, pack, start_language)?;
    for (hotkey, trigger) in &session.triggers {
        log::info!("{hotkey:?}: {trigger}");
    }
    let result = daemon::run(
        &config,
        daemon::Start {
            pack,
            input,
            language: start_language,
            remember_language: overrides.language.is_none(),
        },
        session,
    );
    tray::remove();
    result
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

/// Everything needed once: settings, model, autostart. Windows asks for no permissions. `pack` is
/// the `--pack` option: it is written into new settings, and installed and checked either way.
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
        eprintln!("1/3 settings: wrote {}", config_file.display());
    } else {
        eprintln!("1/3 settings: {} (kept)", config_file.display());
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
        eprintln!("2/3 language pack: {} is installed", pack.id);
    } else if confirm(
        &format!(
            "2/3 language pack: download {} ({}) from Hugging Face?",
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
            "3/3 start Vanuku Dictate when you log in?",
            true,
            assume_yes,
        ),
    };
    let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
    autostart::set(autostart_now, &exe)?;
    eprintln!(
        "3/3 start at login: {}",
        if autostart_now { "on" } else { "off" }
    );

    eprintln!("\nAll set. Shortcuts:");
    for (hotkey, label) in [
        (Hotkey::Talk, "hold to dictate"),
        (Hotkey::TalkTerminal, "hold to dictate into a terminal"),
        (Hotkey::Cancel, "cancel"),
        (Hotkey::NextLanguage, "next language"),
    ] {
        if let Some((_, trigger)) = super::bindings(&config)?.iter().find(|(h, _)| *h == hotkey) {
            eprintln!("  {label}: {}", trigger.describe());
        }
    }
    eprintln!(
        "Start it with `vanuku-dictate run`. Settings: {}",
        config_file.display()
    );
    Ok(())
}

// --------------------------------------------------------- insert-test

/// Type a sample sentence into whatever has focus after a countdown, to check insertion alone.
pub fn insert_test(config: &Config, text: Option<&str>, seconds: u64) -> Result<()> {
    eprintln!("Click into a text field now. Typing in:");
    for left in (1..=seconds).rev() {
        eprintln!("  {left}…");
        std::thread::sleep(Duration::from_secs(1));
    }
    insert::SendInputInserter.paste(
        text.unwrap_or(SAMPLE_TEXT),
        Duration::from_millis(config.paste_delay_ms),
        PasteKey::CtrlV,
        false,
    )?;
    eprintln!(
        "Typed. If nothing appeared and the window is running as administrator, run Vanuku Dictate \
         as administrator too."
    );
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

    match hotkey::hook_installable() {
        Ok(()) => check(true, "keyboard hook", "can be installed".into()),
        Err(e) => check(false, "keyboard hook", e),
    }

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
