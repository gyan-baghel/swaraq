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
//!
//! With `decoding = "live"` the audio is instead sent to the worker as it is recorded (about every
//! 100 ms) and the worker recognises while the key is held ([`crate::live`]). The text is still
//! inserted once, after the key is released, but only the last sentence is left to recognise by then.
//! The main thread wakes regularly during a hold to forward the audio.

use crate::asr::catalog::Pack;
use crate::asr::engine::Engine;
use crate::asr::source::ModelInput;
use crate::audio::capture::Capture;
use crate::audio::resample;
use crate::config::{Config, Decoding, PasteKey};
use crate::error::{Error, Result};
use crate::hold::{Action, HoldTracker, PressEdge};
use crate::live::{self, Feed, Sink};
use crate::platform::{Event, Hotkey, Inserter, KeyEvent, Session, Status, Ui};
use crate::state::{self, State};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

enum Job {
    Dictate {
        samples: Vec<f32>,
        key: PasteKey,
        /// The cancel counter when the job was queued; if it has moved, the user cancelled.
        epoch: u64,
    },
    /// A dictation recognised while it is spoken: the audio arrives on `feed`.
    Live {
        feed: Receiver<Feed>,
        key: PasteKey,
        epoch: u64,
    },
    Language(&'static str),
}

/// How often the main thread forwards the audio of a live dictation.
const FEED_EVERY: Duration = Duration::from_millis(100);

/// A live dictation on the main thread's side: the microphone, and the way to the worker.
struct LiveRecording {
    capture: Capture,
    resampler: resample::Stream,
    feed: mpsc::Sender<Feed>,
    last: Instant,
}

impl LiveRecording {
    fn due_in(&self) -> Duration {
        FEED_EVERY.saturating_sub(self.last.elapsed())
    }

    /// Forward the audio recorded since the last call.
    fn pump(&mut self) -> Result<()> {
        self.last = Instant::now();
        let raw = self.capture.drain();
        if raw.is_empty() {
            return Ok(());
        }
        let samples = self.resampler.push(&raw)?;
        if !samples.is_empty() {
            let _ = self.feed.send(Feed::Audio(samples));
        }
        Ok(())
    }

    /// The key was released: forward the rest and tell the worker the audio has ended. Returns how
    /// many samples did not fit under the recording cap.
    fn finish(self) -> Result<u64> {
        let Self {
            capture,
            mut resampler,
            feed,
            ..
        } = self;
        let dropped = capture.dropped_samples();
        let rest = capture.stop().samples;
        let mut samples = resampler.push(&rest)?;
        samples.extend(resampler.finish()?);
        if !samples.is_empty() {
            let _ = feed.send(Feed::Audio(samples));
        }
        let _ = feed.send(Feed::Finish);
        Ok(dropped)
    }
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
                    Job::Live { feed, key, epoch } => {
                        let cancelled = || cancel_epoch.load(Ordering::SeqCst) != epoch;
                        work_live(&engine, &*inserter, &*ui, &config, &feed, key, &cancelled);
                        if queued.fetch_sub(1, Ordering::SeqCst) == 1 {
                            ui.set_status(Status::Idle);
                        }
                    }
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
            say("Vanuku Dictate could not load its model", &e);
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
    // The mode chosen from the tray last time wins over the setting.
    let mut decoding = state::state_path()
        .map(|path| State::load(&path))
        .unwrap_or_default()
        .start_decoding(config);
    ui.set_decoding(decoding);
    say(
        "Vanuku Dictate is ready",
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
    let mut live: Option<LiveRecording> = None;
    // Which shortcut the current hold belongs to, and so how its text is pasted. A second shortcut
    // pressed during a hold is ignored.
    let mut holding: Option<(Hotkey, PasteKey)> = None;
    loop {
        let mut wait = tracker.deadline().map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(Instant::now())
        });
        if let Some(rec) = &live {
            wait = wait.min(rec.due_in());
        }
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
            Ok(Event::SetDecoding(chosen)) => {
                if chosen != decoding {
                    decoding = chosen;
                    ui.set_decoding(chosen);
                    let what = match chosen {
                        Decoding::Live => {
                            "Speech is recognised while you speak; the text goes in when you let go."
                        }
                        Decoding::OnRelease => "Speech is recognised after you let go of the key.",
                    };
                    log::info!("insertion: {chosen:?}");
                    say("Vanuku Dictate", what);
                    // Remembered like the language: a failure to save must never stop dictation.
                    let saved = state::state_path()
                        .and_then(|path| State::load(&path).with_decoding(chosen).save(&path));
                    if let Err(e) = saved {
                        log::warn!("could not remember the choice: {e}");
                    }
                }
            }
            Ok(Event::EditShortcuts) => {
                if let Err(e) = ui.edit_shortcuts() {
                    log::warn!("{e}");
                    say(
                        "Vanuku Dictate",
                        "The desktop did not open its shortcut editor. Change the shortcuts in \
                         Settings, Keyboard, Shortcuts, or in the settings file.",
                    );
                }
            }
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

        if let Some(rec) = &mut live
            && rec.due_in().is_zero()
            && let Err(e) = rec.pump()
        {
            log::error!("{e}");
            say(
                "Vanuku Dictate could not process the recording",
                &e.to_string(),
            );
            live = None;
            tracker.reset(Instant::now());
            holding = None;
            ui.set_status(Status::Idle);
        }

        match command {
            Some(Hotkey::Cancel) => {
                let busy =
                    recording.is_some() || live.is_some() || queued.load(Ordering::SeqCst) > 0;
                if recording.take().is_some() || live.take().is_some() {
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
                    say("Vanuku Dictate", "Cancelled.");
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
                Ok(capture) if decoding == Decoding::Live => {
                    log::info!("listening, live ({})", capture.device());
                    let resampler = match resample::Stream::new(capture.sample_rate()) {
                        Ok(resampler) => resampler,
                        Err(e) => {
                            log::error!("{e}");
                            say("Vanuku Dictate cannot hear you", &e.to_string());
                            tracker.reset(Instant::now());
                            holding = None;
                            continue;
                        }
                    };
                    let (feed, feed_rx) = mpsc::channel();
                    queued.fetch_add(1, Ordering::SeqCst);
                    let job = Job::Live {
                        feed: feed_rx,
                        key: hold_key.map_or(config.paste, |(_, key)| key),
                        epoch: cancel_epoch.load(Ordering::SeqCst),
                    };
                    if job_tx.send(job).is_err() {
                        return Err(Error::Other(
                            "the speech thread stopped unexpectedly".into(),
                        ));
                    }
                    ui.set_status(Status::Listening);
                    live = Some(LiveRecording {
                        capture,
                        resampler,
                        feed,
                        last: Instant::now(),
                    });
                }
                Ok(capture) => {
                    log::info!("listening ({})", capture.device());
                    ui.set_status(Status::Listening);
                    recording = Some(capture);
                }
                Err(e) => {
                    log::error!("{e}");
                    say("Vanuku Dictate cannot hear you", &e.to_string());
                    tracker.reset(Instant::now());
                    holding = None;
                }
            },
            Action::Stop { held } if live.is_some() => {
                let Some(rec) = live.take() else { continue };
                if held < min_hold {
                    log::info!(
                        "press of {} ms ignored (shorter than {} ms)",
                        held.as_millis(),
                        config.min_hold_ms
                    );
                    // Dropping the feed without `Finish` ends the worker's job without a result.
                    drop(rec);
                    continue;
                }
                ui.set_status(Status::Working);
                match rec.finish() {
                    Ok(dropped) => {
                        if dropped > 0 {
                            log::warn!(
                                "the {} s limit was reached; the rest was not recorded",
                                config.max_seconds
                            );
                        }
                    }
                    Err(e) => {
                        log::error!("{e}");
                        say(
                            "Vanuku Dictate could not process the recording",
                            &e.to_string(),
                        );
                    }
                }
            }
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
                            "Vanuku Dictate could not process the recording",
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
        ui.notify("Vanuku Dictate", &format!("Language: {name}"));
    }
    if remember {
        let saved = state::state_path()
            .and_then(|path| State::load(&path).with_language(pack, next).save(&path));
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
            say("Vanuku Dictate could not recognise that", &e.to_string());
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
            say("Vanuku Dictate could not insert the text", &e.to_string());
        }
    }
}

/// Recognise one live dictation as its audio arrives, inserting each finished sentence.
fn work_live(
    engine: &Engine,
    inserter: &dyn Inserter,
    ui: &dyn Ui,
    config: &Config,
    feed: &Receiver<Feed>,
    key: PasteKey,
    cancelled: &dyn Fn() -> bool,
) {
    let say = |summary: &str, body: &str| {
        if config.notifications {
            ui.notify(summary, body);
        }
    };
    let mut recognizer = match engine.live() {
        Ok(recognizer) => recognizer,
        Err(e) => {
            log::error!("{e}");
            say("Vanuku Dictate could not recognise that", &e.to_string());
            return;
        }
    };
    let started = Instant::now();
    let mut sink = InsertSink::new(inserter, ui, config, key);
    match live::run(&mut recognizer, feed, &mut sink, cancelled) {
        live::Ended::Finished => log::info!(
            "live dictation done: {} characters inserted, {:.1} s from start",
            sink.characters,
            started.elapsed().as_secs_f64()
        ),
        live::Ended::Aborted => log::info!(
            "live dictation dropped ({} characters had been inserted)",
            sink.characters
        ),
        live::Ended::Failed(e) => {
            log::error!("{e}");
            say("Vanuku Dictate could not recognise that", &e);
        }
    }
}

/// How long after the key is released the held text waits before it is pasted, so that the keys of
/// the shortcut are up. Pasting Ctrl+V while Ctrl and Alt are still down is not a paste. The
/// on-release path gets this time from the recognition itself.
const SETTLE: Duration = Duration::from_millis(350);

/// Collects a live dictation's sentences while the key is held, and inserts them all at once when it
/// is released. Typing while the user still holds the shortcut would make the desktop see the
/// shortcut's modifiers released, which ends the hold in the middle of a sentence. The recognising
/// has already been done by then, so only the last sentence is left to wait for.
struct InsertSink<'a> {
    inserter: &'a dyn Inserter,
    ui: &'a dyn Ui,
    config: &'a Config,
    key: PasteKey,
    held: String,
    released_at: Option<Instant>,
    characters: usize,
}

impl<'a> InsertSink<'a> {
    fn new(inserter: &'a dyn Inserter, ui: &'a dyn Ui, config: &'a Config, key: PasteKey) -> Self {
        Self {
            inserter,
            ui,
            config,
            key,
            held: String::new(),
            released_at: None,
            characters: 0,
        }
    }

    fn fail(&self, e: &Error) {
        log::error!("{e}");
        if self.config.notifications {
            self.ui
                .notify("Vanuku Dictate could not insert the text", &e.to_string());
        }
    }
}

impl Sink for InsertSink<'_> {
    fn commit(&mut self, text: &str) {
        // The text itself is only logged at debug level, like on the on-release path.
        log::debug!("sentence: {text}");
        self.held.push_str(text);
    }

    fn released(&mut self) {
        self.released_at = Some(Instant::now());
    }

    fn partial(&mut self, text: &str) {
        if self.config.partial_text {
            self.ui.set_partial(text);
        }
    }

    fn end(&mut self, keep: bool) {
        let text = std::mem::take(&mut self.held);
        let text = text.trim();
        if !keep || text.is_empty() {
            return;
        }
        if let Some(released_at) = self.released_at {
            std::thread::sleep(SETTLE.saturating_sub(released_at.elapsed()));
        }
        let delay = Duration::from_millis(self.config.paste_delay_ms);
        let mut stream = match self
            .inserter
            .begin(delay, self.key, self.config.restore_clipboard)
        {
            Ok(stream) => stream,
            Err(e) => return self.fail(&e),
        };
        match stream.push(text) {
            Ok(()) => self.characters = text.chars().count(),
            Err(e) => self.fail(&e),
        }
        stream.finish();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::InsertStream;
    use std::sync::Mutex;

    /// Records what would be pasted, and how often a live insertion was started.
    #[derive(Default)]
    struct Fake {
        pushed: Mutex<Vec<String>>,
        begun: Mutex<usize>,
        finished: Mutex<usize>,
    }

    struct FakeStream<'a>(&'a Fake);

    impl InsertStream for FakeStream<'_> {
        fn push(&mut self, text: &str) -> Result<()> {
            self.0.pushed.lock().unwrap().push(text.to_owned());
            Ok(())
        }
        fn finish(self: Box<Self>) {
            *self.0.finished.lock().unwrap() += 1;
        }
    }

    impl Inserter for Fake {
        fn paste(&self, _: &str, _: Duration, _: PasteKey, _: bool) -> Result<()> {
            unreachable!("a live dictation uses `begin`")
        }
        fn begin<'a>(
            &'a self,
            _: Duration,
            _: PasteKey,
            _: bool,
        ) -> Result<Box<dyn InsertStream + 'a>> {
            *self.begun.lock().unwrap() += 1;
            Ok(Box::new(FakeStream(self)))
        }
    }

    struct NoUi;
    impl Ui for NoUi {
        fn notify(&self, _: &str, _: &str) {}
        fn set_status(&self, _: Status) {}
        fn set_language(&self, _: &str) {}
    }

    fn sink<'a>(fake: &'a Fake, config: &'a Config) -> InsertSink<'a> {
        InsertSink::new(fake, &NoUi, config, PasteKey::CtrlV)
    }

    #[test]
    fn nothing_is_typed_while_the_key_is_held() {
        let (fake, config) = (Fake::default(), Config::default());
        let mut sink = sink(&fake, &config);
        sink.commit("एक दो.");
        sink.commit(" तीन चार.");
        assert_eq!(*fake.begun.lock().unwrap(), 0, "no insertion until the end");
        assert!(fake.pushed.lock().unwrap().is_empty());
    }

    #[test]
    fn everything_is_inserted_at_once_after_the_release() {
        let (fake, config) = (Fake::default(), Config::default());
        let mut sink = sink(&fake, &config);
        sink.commit("एक दो.");
        sink.commit(" तीन चार.");
        sink.released();
        sink.commit(" पाँच.");
        sink.end(true);
        assert_eq!(*fake.pushed.lock().unwrap(), ["एक दो. तीन चार. पाँच."]);
        assert_eq!(*fake.begun.lock().unwrap(), 1);
        assert_eq!(*fake.finished.lock().unwrap(), 1);
        assert_eq!(sink.characters, "एक दो. तीन चार. पाँच.".chars().count());
    }

    #[test]
    fn a_cancelled_dictation_inserts_nothing_and_leaves_the_clipboard_alone() {
        let (fake, config) = (Fake::default(), Config::default());
        let mut sink = sink(&fake, &config);
        sink.commit("एक दो.");
        sink.end(false);
        assert_eq!(*fake.begun.lock().unwrap(), 0);
        assert!(fake.pushed.lock().unwrap().is_empty());
    }

    #[test]
    fn silence_touches_nothing() {
        let (fake, config) = (Fake::default(), Config::default());
        let mut sink = sink(&fake, &config);
        sink.released();
        sink.end(true);
        assert_eq!(*fake.begun.lock().unwrap(), 0);
    }
}
