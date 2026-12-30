//! The dictation daemon and the commands around it: `run`, `setup`, `doctor`, `insert-test`.
//!
//! One thread per concern, joined by channels (Architecture.md, "Threading model"):
//!
//! * the **main thread** reads shortcut events, turns them into start and stop, and owns the
//!   microphone (a cpal stream must stay on the thread that made it);
//! * the **worker thread** owns the speech model, decodes each recording and pastes the result, one
//!   at a time. A new recording can start while the previous one is still being decoded.
//! * the portal layer has its own small threads for signals.

use crate::asr::catalog::{self, Pack};
use crate::asr::engine::Engine;
use crate::asr::install;
use crate::asr::source::{DiskSource, ModelSource};
use crate::audio::capture::Capture;
use crate::audio::resample;
use crate::cli::{install_pack, mib};
use crate::config::{self, Config, PasteKey};
use crate::error::{Error, Result};
use crate::hold::{Action, HoldTracker};
use crate::linux::shortcuts::{self, Binding, HOLD_TERMINAL, HOLD_TO_TALK, KeyEvent};
use crate::linux::typist::{self, Typist};
use crate::linux::{APP_ID, desktop, notify, portal, settings};
use crate::paths;
use std::io::{BufRead, IsTerminal, Write};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long to wait for the user to answer a permission dialog.
const DIALOG_WAIT: Duration = Duration::from_secs(300);

const SAMPLE_TEXT: &str = "नमस्ते, यह स्वरक लाइट का परीक्षण है।";

/// The shortcuts to ask the desktop for.
fn bindings(config: &Config) -> Vec<Binding<'_>> {
    let mut list = vec![Binding {
        id: HOLD_TO_TALK,
        description: "Hold to dictate",
        suggestion: &config.trigger,
    }];
    if !config.terminal_trigger.trim().is_empty() {
        list.push(Binding {
            id: HOLD_TERMINAL,
            description: "Hold to dictate into a terminal",
            suggestion: &config.terminal_trigger,
        });
    }
    list
}

fn pack_of(config: &Config) -> Result<&'static Pack> {
    catalog::find(&config.pack).ok_or_else(|| Error::UnknownPack(config.pack.clone()))
}

/// Load the settings, applying a `--language` given on the command line.
pub fn load_config(language: Option<&str>) -> Result<Config> {
    let mut config = Config::load(&config::config_path()?)?;
    if let Some(language) = language {
        config.language = language.to_owned();
        config
            .validate()
            .map_err(|e| Error::Config(format!("--language: {e}")))?;
    }
    Ok(config)
}

// ----------------------------------------------------------------- run

pub fn run(config: Config) -> Result<()> {
    let pack = pack_of(&config)?;
    let models_dir = paths::models_dir()?;
    let conn = portal::connect(APP_ID)?;

    let input = match DiskSource::new(models_dir).open(pack.id) {
        Ok(input) => input,
        Err(e @ Error::NotInstalled(_)) => {
            say(
                &conn,
                &config,
                "Swaraq Lite needs a language pack",
                "Run `swaraq-lite setup` in a terminal.",
            );
            return Err(e);
        }
        Err(e) => return Err(e),
    };

    log::info!(
        "asking the desktop for the hotkey and keyboard access (a dialog appears the first time)"
    );
    let shortcut = shortcuts::bind(&conn, &bindings(&config), DIALOG_WAIT)?;
    let typist = Typist::open(&conn, &typist::token_file()?, DIALOG_WAIT)?;
    log::info!("hotkey: {}", shortcut.trigger(HOLD_TO_TALK));
    if shortcut.triggers.contains_key(HOLD_TERMINAL) {
        log::info!("terminal hotkey: {}", shortcut.trigger(HOLD_TERMINAL));
    }

    // The worker loads the model on its own thread and keeps it there.
    let (job_tx, job_rx) = mpsc::channel::<(Vec<f32>, PasteKey)>();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<f64, String>>();
    {
        let (conn, config) = (conn.clone(), config.clone());
        let language = config.language.clone();
        std::thread::spawn(move || {
            let started = Instant::now();
            let engine = match Engine::load(input, pack, &language) {
                Ok(engine) => engine,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(started.elapsed().as_secs_f64()));
            for (samples, key) in job_rx {
                work(&engine, &typist, &conn, &config, &samples, key);
            }
        });
    }
    match ready_rx.recv() {
        Ok(Ok(seconds)) => log::info!("model ready in {seconds:.2} s"),
        Ok(Err(e)) => {
            say(&conn, &config, "Swaraq Lite could not load its model", &e);
            return Err(Error::Model(e));
        }
        Err(_) => {
            return Err(Error::Other(
                "the speech thread stopped unexpectedly".into(),
            ));
        }
    }

    let repeat = settings::key_repeat();
    let silence = settings::release_silence(repeat);
    log::debug!("key repeat: {repeat:?}, release silence: {silence:?}");
    say(
        &conn,
        &config,
        "Swaraq Lite is ready",
        &format!(
            "Hold the shortcut ({}) and speak, then let go. Language: {}.",
            shortcut.trigger(HOLD_TO_TALK),
            config.language
        ),
    );
    log::info!(
        "ready; hold the shortcut and speak (language {})",
        config.language
    );

    let min_hold = Duration::from_millis(config.min_hold_ms);
    let mut tracker = HoldTracker::new(silence);
    let mut recording: Option<Capture> = None;
    // Which shortcut the current hold belongs to, and so how its text is pasted. A second shortcut
    // pressed during a hold is ignored.
    let mut holding: Option<(&'static str, PasteKey)> = None;
    loop {
        let wait = tracker.deadline().map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(Instant::now())
        });
        let action = match shortcut.events.recv_timeout(wait) {
            Ok((id, event)) => {
                let key = if id == HOLD_TERMINAL {
                    PasteKey::CtrlShiftV
                } else {
                    config.paste
                };
                match (event, holding) {
                    (KeyEvent::Activated(at), None) => {
                        holding = Some((id, key));
                        tracker.on_activated(at)
                    }
                    (KeyEvent::Activated(at), Some((owner, _))) if owner == id => {
                        tracker.on_activated(at)
                    }
                    (KeyEvent::Deactivated(at), Some((owner, _))) if owner == id => {
                        tracker.on_deactivated(at)
                    }
                    _ => Action::Nothing,
                }
            }
            Err(RecvTimeoutError::Timeout) => tracker.on_tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Error::Portal(
                    "the desktop stopped sending shortcut events".into(),
                ));
            }
        };
        // A press the tracker declined (for instance a bounce right after a release) starts no hold.
        let hold_key = holding;
        if !tracker.is_held() {
            holding = None;
        }
        match action {
            Action::Nothing => {}
            Action::Start => match Capture::start(None, config.max_seconds) {
                Ok(capture) => {
                    log::info!("listening ({})", capture.device());
                    recording = Some(capture);
                }
                Err(e) => {
                    log::error!("{e}");
                    say(
                        &conn,
                        &config,
                        "Swaraq Lite cannot hear you",
                        &e.to_string(),
                    );
                }
            },
            Action::Stop { held } => {
                let paste_key = hold_key.map_or(config.paste, |(_, key)| key);
                let Some(capture) = recording.take() else {
                    continue;
                };
                let recorded = capture.stop();
                if held < min_hold {
                    log::info!(
                        "press of {} ms ignored (shorter than {} ms)",
                        held.as_millis(),
                        config.min_hold_ms
                    );
                    continue;
                }
                if recorded.dropped_samples > 0 {
                    log::warn!(
                        "the {} s limit was reached; the rest was not recorded",
                        config.max_seconds
                    );
                }
                let rate = recorded.sample_rate;
                match resample::to_16k(recorded.samples, rate) {
                    Ok(samples) => {
                        log::info!("heard {:.1} s", samples.len() as f32 / 16_000.0);
                        if job_tx.send((samples, paste_key)).is_err() {
                            return Err(Error::Other(
                                "the speech thread stopped unexpectedly".into(),
                            ));
                        }
                    }
                    Err(e) => {
                        log::error!("{e}");
                        say(
                            &conn,
                            &config,
                            "Swaraq Lite could not process the recording",
                            &e.to_string(),
                        );
                    }
                }
            }
        }
    }
}

/// Decode one recording and insert the text.
fn work(
    engine: &Engine,
    typist: &Typist,
    conn: &zbus::blocking::Connection,
    config: &Config,
    samples: &[f32],
    key: PasteKey,
) {
    let started = Instant::now();
    let text = match engine.transcribe(samples) {
        Ok(text) => text.trim().to_owned(),
        Err(e) => {
            log::error!("{e}");
            say(
                conn,
                config,
                "Swaraq Lite could not recognise that",
                &e.to_string(),
            );
            return;
        }
    };
    if text.is_empty() {
        log::info!("nothing recognised");
        return;
    }
    log::info!(
        "recognised {} characters in {:.2} s",
        text.chars().count(),
        started.elapsed().as_secs_f64()
    );
    // The text itself is only logged at debug level, so the default log never holds what was said.
    log::debug!("text: {text}");
    match typist.paste(
        &text,
        Duration::from_millis(config.paste_delay_ms),
        key,
        config.restore_clipboard,
    ) {
        Ok(()) => log::info!("inserted"),
        Err(e) => {
            log::error!("{e}");
            say(
                conn,
                config,
                "Swaraq Lite could not insert the text",
                &e.to_string(),
            );
        }
    }
}

fn say(conn: &zbus::blocking::Connection, config: &Config, summary: &str, body: &str) {
    if config.notifications {
        notify::show(conn, summary, body);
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

/// Everything needed once: settings, model, desktop entry, autostart, permissions.
pub fn setup(assume_yes: bool, autostart_flag: Option<bool>) -> Result<()> {
    let config_file = config::config_path()?;
    if !config_file.exists() {
        if let Some(dir) = config_file.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;
        }
        std::fs::write(&config_file, config::DEFAULT_FILE)
            .map_err(|e| Error::io(format!("writing {}", config_file.display()), e))?;
        eprintln!("1/5 settings: wrote {}", config_file.display());
    } else {
        eprintln!("1/5 settings: {} (kept)", config_file.display());
    }
    let config = Config::load(&config_file)?;
    let pack = pack_of(&config)?;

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
            "a language pack is needed; run `swaraq-lite setup` again to download it".into(),
        ));
    }

    let entry = desktop::install_entry()?;
    eprintln!("3/5 desktop entry: {}", entry.display());

    let autostart = match autostart_flag {
        Some(choice) => choice,
        None => confirm("4/5 start Swaraq Lite when you log in?", true, assume_yes),
    };
    desktop::set_autostart(autostart)?;
    eprintln!(
        "4/5 start at login: {}",
        if autostart { "on" } else { "off" }
    );

    eprintln!(
        "5/5 permissions: your desktop will ask to allow the shortcut{} and to allow pasting text. \
         Approve them; it asks only once.",
        if config.terminal_trigger.trim().is_empty() {
            ""
        } else {
            "s"
        }
    );
    let conn = portal::connect(APP_ID)?;
    let shortcut = shortcuts::bind(&conn, &bindings(&config), DIALOG_WAIT)?;
    Typist::open(&conn, &typist::token_file()?, DIALOG_WAIT)?;
    eprintln!("\nAll set. Hotkey: {}", shortcut.trigger(HOLD_TO_TALK));
    if shortcut.triggers.contains_key(HOLD_TERMINAL) {
        eprintln!("In a terminal hold: {}", shortcut.trigger(HOLD_TERMINAL));
    }
    eprintln!("Start it with `swaraq-lite run` (it starts by itself at login if you said yes).");
    eprintln!(
        "Hold the shortcut, speak, let go. Settings: {}",
        config_file.display()
    );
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

pub fn doctor() -> Result<()> {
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

    let pack = pack_of(&config)?;
    let models_dir = paths::models_dir()?;
    check(
        install::is_installed(&models_dir, pack),
        "language pack",
        format!(
            "{} {}",
            pack.id,
            if install::is_installed(&models_dir, pack) {
                "installed"
            } else {
                "missing: run `swaraq-lite setup`"
            }
        ),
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
                "missing: run `swaraq-lite setup`"
            }
        ),
    );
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
