//! The dictation loop, the same on every platform.
//!
//! One thread per concern, joined by channels (docs/Architecture.md, "Threading model"):
//!
//! * the **main thread** (this function) reads [`Event`]s, turns shortcut presses into start and
//!   stop, and owns the microphone (a cpal stream must stay on the thread that made it);
//! * the **worker thread** owns the speech model, decodes each recording and inserts the result,
//!   one at a time. A new recording can start while the previous one is still being decoded;
//! * the platform has its own small threads for the desktop's signals.
//!
//! Cancelling does not interrupt a decode that has started. It makes the result be dropped instead
//! of inserted, which is what the user sees.

use crate::asr::catalog::Pack;
use crate::asr::engine::Engine;
use crate::asr::source::ModelInput;
use crate::audio::capture::Capture;
use crate::audio::resample;
use crate::config::{Config, PasteKey};
use crate::error::{Error, Result};
use crate::hold::{Action, HoldTracker, PressEdge};
use crate::platform::{Event, Hotkey, KeyEvent, Session, Status, Ui};
use crate::state::{self, State};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

enum Job {
    Dictate {
        samples: Vec<f32>,
        key: PasteKey,
        /// The cancel counter when the job was queued; if it has moved, the user cancelled.
        epoch: u64,
    },
    Language(&'static str),
}

/// What the loop needs to know about the language, besides the engine.
pub struct Start {
    pub pack: &'static Pack,
    pub input: ModelInput,
    /// The language to begin with.
    pub language: &'static str,
    /// Remember a language chosen while running. Off when the language came from `--language`.
    pub remember_language: bool,
}

pub fn run(config: &Config, start: Start, session: Session) -> Result<()> {
    let Session {
        events,
        inserter,
        ui,
        release_silence,
        triggers: _,
    } = session;
    let pack = start.pack;
    let remember = start.remember_language;
    let say = |summary: &str, body: &str| {
        if config.notifications {
            ui.notify(summary, body);
        }
    };

    ui.set_status(Status::Loading);
    ui.set_language(start.language);

    let cancel_epoch = Arc::new(AtomicU64::new(0));
    let queued = Arc::new(AtomicUsize::new(0));
    let (job_tx, job_rx) = mpsc::channel::<Job>();
    let (ready_tx, ready_rx) = mpsc::channel::<std::result::Result<f64, String>>();
    {
        let (ui, config) = (ui.clone(), config.clone());
        let (cancel_epoch, queued) = (cancel_epoch.clone(), queued.clone());
        let (input, language) = (start.input, start.language);
        std::thread::spawn(move || {
            let started = Instant::now();
            let mut engine = match Engine::load(input, pack, language) {
                Ok(engine) => engine,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                    return;
                }
            };
            let _ = ready_tx.send(Ok(started.elapsed().as_secs_f64()));
            for job in job_rx {
                match job {
                    Job::Language(code) => match engine.set_language(pack, code) {
                        Ok(()) => log::info!("language: {code}"),
                        Err(e) => log::error!("{e}"),
                    },
                    Job::Dictate {
                        samples,
                        key,
                        epoch,
                    } => {
                        let cancelled = || cancel_epoch.load(Ordering::SeqCst) != epoch;
                        work(
                            &engine, &*inserter, &*ui, &config, &samples, key, &cancelled,
                        );
                        // Idle again only when nothing else is waiting.
                        if queued.fetch_sub(1, Ordering::SeqCst) == 1 {
                            ui.set_status(Status::Idle);
                        }
                    }
                }
            }
        });
    }
    match ready_rx.recv() {
        Ok(Ok(seconds)) => log::info!("model ready in {seconds:.2} s"),
        Ok(Err(e)) => {
            say("Swaraq Lite could not load its model", &e);
            return Err(Error::Model(e));
        }
        Err(_) => {
            return Err(Error::Other(
                "the speech thread stopped unexpectedly".into(),
            ));
        }
    }
    ui.set_status(Status::Idle);

    let mut language = start.language;
    say(
        "Swaraq Lite is ready",
        &format!("Hold the shortcut and speak, then let go. Language: {language}."),
    );
    log::info!("ready; hold the shortcut and speak (language {language})");

    let min_hold = Duration::from_millis(config.min_hold_ms);
    let mut tracker = HoldTracker::new(release_silence);
    let mut edges = [
        (Hotkey::Cancel, PressEdge::new(release_silence)),
        (Hotkey::NextLanguage, PressEdge::new(release_silence)),
    ];
    let mut recording: Option<Capture> = None;
    // Which shortcut the current hold belongs to, and so how its text is pasted. A second shortcut
    // pressed during a hold is ignored.
    let mut holding: Option<(Hotkey, PasteKey)> = None;
    loop {
        let wait = tracker.deadline().map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(Instant::now())
        });
        let mut action = Action::Nothing;
        let mut command = None;
        match events.recv_timeout(wait) {
            Ok(Event::Key(hotkey @ (Hotkey::Talk | Hotkey::TalkTerminal), event)) => {
                let key = if hotkey == Hotkey::TalkTerminal {
                    PasteKey::CtrlShiftV
                } else {
                    config.paste
                };
                action = match (event, holding) {
                    (KeyEvent::Activated(at), None) => {
                        holding = Some((hotkey, key));
                        tracker.on_activated(at)
                    }
                    (KeyEvent::Activated(at), Some((owner, _))) if owner == hotkey => {
                        tracker.on_activated(at)
                    }
                    (KeyEvent::Deactivated(at), Some((owner, _))) if owner == hotkey => {
                        tracker.on_deactivated(at)
                    }
                    _ => Action::Nothing,
                };
            }
            Ok(Event::Key(hotkey, event)) => {
                if let Some((_, edge)) = edges.iter_mut().find(|(h, _)| *h == hotkey) {
                    match event {
                        KeyEvent::Activated(at) if edge.activated(at) => command = Some(hotkey),
                        KeyEvent::Activated(_) => {}
                        KeyEvent::Deactivated(_) => edge.deactivated(),
                    }
                }
            }
            Ok(Event::SetLanguage(code)) => match pack.language_code(&code) {
                Some(code) => {
                    switch_language(&mut language, code, pack, &job_tx, &*ui, config, remember)
                }
                None => log::warn!("an unknown language `{code}` was requested"),
            },
            Ok(Event::Quit) => {
                log::info!("quitting");
                return Ok(());
            }
            Err(RecvTimeoutError::Timeout) => action = tracker.on_tick(Instant::now()),
            Err(RecvTimeoutError::Disconnected) => {
                return Err(Error::Other(
                    "the desktop stopped sending shortcut events".into(),
                ));
            }
        }

        match command {
            Some(Hotkey::Cancel) => {
                let busy = recording.is_some() || queued.load(Ordering::SeqCst) > 0;
                if recording.take().is_some() {
                    log::info!("cancelled the recording");
                }
                tracker.reset(Instant::now());
                holding = None;
                if queued.load(Ordering::SeqCst) > 0 {
                    log::info!("cancelled the dictation in progress");
                }
                cancel_epoch.fetch_add(1, Ordering::SeqCst);
                if busy {
                    ui.set_status(Status::Idle);
                    say("Swaraq Lite", "Cancelled.");
                }
                continue;
            }
            Some(Hotkey::NextLanguage) => {
                let codes: Vec<&'static str> = pack.languages.iter().map(|(_, c)| *c).collect();
                let at = codes.iter().position(|c| *c == language).unwrap_or(0);
                let next = codes[(at + 1) % codes.len()];
                switch_language(&mut language, next, pack, &job_tx, &*ui, config, remember);
                continue;
            }
            _ => {}
        }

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
                    ui.set_status(Status::Listening);
                    recording = Some(capture);
                }
                Err(e) => {
                    log::error!("{e}");
                    say("Swaraq Lite cannot hear you", &e.to_string());
                    tracker.reset(Instant::now());
                    holding = None;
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
                    if queued.load(Ordering::SeqCst) == 0 {
                        ui.set_status(Status::Idle);
                    }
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
                        ui.set_status(Status::Working);
                        queued.fetch_add(1, Ordering::SeqCst);
                        let job = Job::Dictate {
                            samples,
                            key: paste_key,
                            epoch: cancel_epoch.load(Ordering::SeqCst),
                        };
                        if job_tx.send(job).is_err() {
                            return Err(Error::Other(
                                "the speech thread stopped unexpectedly".into(),
                            ));
                        }
                    }
                    Err(e) => {
                        log::error!("{e}");
                        ui.set_status(Status::Idle);
                        say(
                            "Swaraq Lite could not process the recording",
                            &e.to_string(),
                        );
                    }
                }
            }
        }
    }
}

fn switch_language(
    current: &mut &'static str,
    next: &'static str,
    pack: &Pack,
    jobs: &mpsc::Sender<Job>,
    ui: &dyn Ui,
    config: &Config,
    remember: bool,
) {
    if *current == next {
        return;
    }
    *current = next;
    let _ = jobs.send(Job::Language(next));
    ui.set_language(next);
    let name = pack
        .languages
        .iter()
        .find(|(_, code)| *code == next)
        .map_or(next, |(name, _)| *name);
    log::info!("language: {name} ({next})");
    if config.notifications {
        ui.notify("Swaraq Lite", &format!("Language: {name}"));
    }
    if remember {
        let saved = state::state_path().and_then(|path| {
            State {
                language: Some(next.to_owned()),
            }
            .save(&path)
        });
        if let Err(e) = saved {
            log::warn!("could not remember the language: {e}");
        }
    }
}

/// Decode one recording and insert the text, unless the user cancelled meanwhile.
fn work(
    engine: &Engine,
    inserter: &dyn crate::platform::Inserter,
    ui: &dyn Ui,
    config: &Config,
    samples: &[f32],
    key: PasteKey,
    cancelled: &dyn Fn() -> bool,
) {
    let say = |summary: &str, body: &str| {
        if config.notifications {
            ui.notify(summary, body);
        }
    };
    if cancelled() {
        log::info!("dictation dropped (cancelled)");
        return;
    }
    let started = Instant::now();
    let text = match engine.transcribe(samples) {
        Ok(text) => text.trim().to_owned(),
        Err(e) => {
            log::error!("{e}");
            say("Swaraq Lite could not recognise that", &e.to_string());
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
    if cancelled() {
        log::info!("dictation dropped (cancelled)");
        return;
    }
    match inserter.paste(
        &text,
        Duration::from_millis(config.paste_delay_ms),
        key,
        config.restore_clipboard,
    ) {
        Ok(()) => log::info!("inserted"),
        Err(e) => {
            log::error!("{e}");
            say("Swaraq Lite could not insert the text", &e.to_string());
        }
    }
}
