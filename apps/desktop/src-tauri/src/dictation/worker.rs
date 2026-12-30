use super::*;
use crate::transcribe::Preview;
#[allow(clippy::too_many_arguments)]
pub(super) fn run_session(
    app: &AppHandle,
    state: &DictationState,
    id: &str,
    settings: &Value,
    privacy: u64,
    control: &Arc<Control>,
    live: bool,
    mode: Mode,
) -> Result<(), String> {
    if control.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let formatter = formatting::Formatter::new(settings)?;
    let mut decoder = decoder::Decoder::load(app, settings)?;
    if control.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let mut runtime = NativeSession {
        app,
        state,
        id,
        settings,
        privacy,
        control,
    };
    drive(&mut runtime, &mut decoder, &formatter, control, live, mode)
}

struct NativeSession<'a> {
    app: &'a AppHandle,
    state: &'a DictationState,
    id: &'a str,
    settings: &'a Value,
    privacy: u64,
    control: &'a Control,
}
impl NativeSession<'_> {
    fn start(
        &mut self,
        sink: crate::audio::capture::Sink,
        errors: crate::audio::capture::ErrorSink,
    ) -> Result<(), String> {
        self.state.capture.start_with_errors(
            self.settings["microphoneId"]
                .as_str()
                .filter(|s| *s != "default")
                .map(str::to_string),
            sink,
            errors,
        )
    }
    fn stop(&mut self) {
        self.state.capture.stop();
    }
    fn phase(&mut self, phase: Phase) {
        self.state
            .update(self.app, self.id, |s| s.snapshot.phase = phase);
    }
    fn audio(&mut self, sequence: u64, level: f32) {
        let _ = self.app.emit(
            "dictation-audio-level",
            json!({"sessionId":self.id,"sequence":sequence,"level":level}),
        );
    }
    fn preview(&mut self, text: &str) {
        self.state
            .update(self.app, self.id, |s| s.snapshot.partial_text = text.into());
    }
    fn error(&mut self, error: SessionError) {
        self.state
            .update(self.app, self.id, |s| s.snapshot.error = Some(error));
    }
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.state.snapshot()
    }
    fn commit(&mut self, text: &str) {
        self.state.update(self.app, self.id, |s| {
            if !self.control.cancel.load(Ordering::SeqCst) {
                flow::commit(&mut s.snapshot, text);
                s.last = s.snapshot.final_text.clone().unwrap_or_default();
            }
        });
    }
    fn deliver(&mut self) -> Result<(), String> {
        deliver(self.app, self.state, self.id, self.settings, self.control)
    }
    fn save_history(&mut self) {
        save_history(self.app, self.state, self.id, self.settings, self.privacy);
    }
}
fn drive(
    runtime: &mut NativeSession<'_>,
    decoder: &mut impl Decode,
    formatter: &formatting::Formatter,
    control: &Arc<Control>,
    live: bool,
    mode: Mode,
) -> Result<(), String> {
    let result = drive_audio(runtime, decoder, formatter, control, live, mode);
    runtime.stop();
    // After capture has acknowledged stop, discarded queued blocks no longer
    // belong to a live session (including cancellation and decoder failures).
    control.queued.store(0, Ordering::SeqCst);
    result
}
fn drive_audio(
    runtime: &mut NativeSession<'_>,
    decoder: &mut impl Decode,
    formatter: &formatting::Formatter,
    control: &Arc<Control>,
    live: bool,
    mode: Mode,
) -> Result<(), String> {
    if control.stop.load(Ordering::SeqCst) {
        return Ok(());
    }
    let (tx, rx) = mpsc::sync_channel::<Block>(1600);
    let sink = tx.clone();
    let (error_tx, error_rx) = mpsc::sync_channel(1);
    let flags = control.clone();
    let error_flags = control.clone();
    runtime.start(
        Box::new(move |block| {
            let count = block.samples.len();
            let admitted = flags.admit(count);
            if !admitted {
                flags.overflow.store(true, Ordering::SeqCst);
                flags.stop.store(true, Ordering::SeqCst);
                return;
            }
            if sink.try_send(block).is_err() {
                flags.queued.fetch_sub(count, Ordering::SeqCst);
                flags.overflow.store(true, Ordering::SeqCst);
                flags.stop.store(true, Ordering::SeqCst);
            }
        }),
        Box::new(move |error| {
            error_flags.capture_failed.store(true, Ordering::SeqCst);
            error_flags.stop.store(true, Ordering::SeqCst);
            let _ = error_tx.try_send(error);
        }),
    )?;
    runtime.phase(Phase::Listening);
    let mut tx = Some(tx);
    let mut endpoint = endpoint::Endpoint::default();
    let mut sequence = 0;
    let mut last_audio = None::<std::time::Instant>;
    let mut preview = String::new();
    let mut failure = None;
    loop {
        if control.cancel.load(Ordering::SeqCst) {
            runtime.stop();
            return Ok(());
        }
        if control.overflow.load(Ordering::SeqCst) && failure.is_none() {
            failure = Some("Audio queue limit reached; only accepted audio was retained".into());
        }
        if let Ok(error) = error_rx.try_recv() {
            runtime.error(SessionError::new("microphone_failed", error.clone()));
            failure = Some(error);
            control.stop.store(true, Ordering::SeqCst);
        }
        if control.stop.load(Ordering::SeqCst) && tx.is_some() {
            runtime.stop();
            tx.take();
            runtime.phase(Phase::Transcribing);
        }
        match rx.recv_timeout(std::time::Duration::from_millis(20)) {
            Ok(block) => {
                control
                    .queued
                    .fetch_sub(block.samples.len(), Ordering::SeqCst);
                sequence += 1;
                let now = std::time::Instant::now();
                if last_audio.is_none_or(|last| now.duration_since(last).as_millis() >= 34) {
                    last_audio = Some(now);
                    runtime.audio(sequence, block.rms.clamp(0., 1.));
                }
                match decoder.preview(&block.samples)? {
                    Some(Preview::Append(text)) if !text.is_empty() => {
                        preview.push_str(&text);
                        runtime.preview(&preview);
                    }
                    Some(Preview::Replace(text)) => {
                        preview = text;
                        runtime.preview(&preview);
                    }
                    _ => (),
                }
                let segments = endpoint.push(&block.samples, live);
                if endpoint.full() {
                    failure = Some(
                        "Speech segment reached 60 seconds; pause before starting again".into(),
                    );
                    control.stop.store(true, Ordering::SeqCst);
                }
                for segment in segments {
                    finalize(
                        runtime,
                        control,
                        formatter,
                        decoder,
                        &segment,
                        live && failure.is_none(),
                        mode,
                    )?;
                    preview.clear();
                    if runtime.snapshot()?.delivery.uncertain || runtime.snapshot()?.error.is_some()
                    {
                        failure = Some(
                            "Insertion stopped; retained text is available for recovery".into(),
                        );
                        control.stop.store(true, Ordering::SeqCst);
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => (),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }
    if control.overflow.load(Ordering::SeqCst) {
        failure = Some("Audio queue limit reached; only accepted audio was retained".into());
    }
    if let Ok(error) = error_rx.try_recv() {
        runtime.error(SessionError::new("microphone_failed", error.clone()));
        failure = Some(error);
    }
    if !control.cancel.load(Ordering::SeqCst) {
        if let Some(segment) = endpoint.finish() {
            finalize(
                runtime,
                control,
                formatter,
                decoder,
                &segment,
                failure.is_none(),
                mode,
            )?;
        }
    }
    if control.overflow.load(Ordering::SeqCst) {
        failure = Some("Audio queue limit reached; only accepted audio was retained".into());
    }
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(())
}
fn finalize(
    runtime: &mut NativeSession<'_>,
    control: &Control,
    formatter: &formatting::Formatter,
    decoder: &mut impl Decode,
    segment: &[f32],
    insert: bool,
    mode: Mode,
) -> Result<(), String> {
    let Some(text) = decoder::phrase(decoder, formatter, segment, &control.cancel)? else {
        return Ok(());
    };
    runtime.commit(&text);
    if insert && mode == Mode::Dictation && !control.capture_failed.load(Ordering::SeqCst) {
        runtime.deliver()?;
    }
    runtime.save_history();
    Ok(())
}
pub(super) fn deliver(
    app: &AppHandle,
    state: &DictationState,
    id: &str,
    settings: &Value,
    control: &Control,
) -> Result<(), String> {
    let snapshot = state.snapshot()?;
    snapshot.matches(id)?;
    let text = flow::remaining(&snapshot)?;
    if text.is_empty() || control.cancel.load(Ordering::SeqCst) {
        return Ok(());
    }
    state.update(app, id, |inner| {
        inner.snapshot.delivery.active = true;
        inner.snapshot.delivery.sequence += 1;
        if inner.snapshot.phase != Phase::Listening {
            inner.snapshot.phase = Phase::Inserting;
        }
    });
    let method = if settings["insertMethod"] == "paste" {
        InsertMethod::Paste
    } else {
        InsertMethod::Type
    };
    let result = delivery::emit(&text, method, &control.cancel);
    state.update(app, id, |inner| {
        flow::receipt(&mut inner.snapshot, result);
    });
    Ok(())
}
fn save_history(app: &AppHandle, state: &DictationState, id: &str, settings: &Value, privacy: u64) {
    let Ok(snapshot) = state.snapshot() else {
        return;
    };
    let Some(text) = snapshot.final_text.filter(|s| !s.is_empty()) else {
        return;
    };
    let outcome = if snapshot.outcome == Some(Outcome::Cancelled) {
        "cancelled"
    } else if snapshot
        .error
        .as_ref()
        .is_some_and(|e| e.code != "insertion_failed")
    {
        "failed"
    } else if snapshot.mode == Mode::Scratchpad {
        "scratchpad-ready"
    } else if snapshot.delivery.uncertain || snapshot.delivery.emitted_chars < text.chars().count()
    {
        "insertion-failed"
    } else {
        "inserted"
    };
    let mut entry = json!({"id":id,"text":text,"createdAt":chrono::Utc::now().to_rfc3339(),"modelId":settings["model"],"language":settings["language"],"outcome":outcome});
    let record_id = id.to_string();
    let result = tauri::async_runtime::block_on(crate::storage::run(app.clone(), move |data| {
        let allowed = data.privacy_generation == privacy
            && !data.deleted_sessions.contains(&record_id)
            && data.settings.snapshot.value["historyEnabled"] == true;
        if !allowed {
            return Ok(None);
        }
        crate::history::session_upsert(data, privacy, &mut entry).map(Some)
    }));
    state.update(app, id, |inner| {
        inner.snapshot.history = match result {
            Ok(None) => crate::session::HistoryState {
                status: HistoryStatus::NotRequested,
                error: None,
            },
            Ok(Some(saved)) if saved.persistence == "saved" => crate::session::HistoryState {
                status: HistoryStatus::Saved,
                error: None,
            },
            other => crate::session::HistoryState {
                status: HistoryStatus::Failed,
                error: Some(SessionError::new(
                    "history_save_failed",
                    match other {
                        Ok(Some(s)) => s
                            .error
                            .map(|e| e.message)
                            .unwrap_or("History not saved".into()),
                        Err(e) => e.message,
                        _ => unreachable!(),
                    },
                )),
            },
        };
    });
}
pub(super) fn complete(
    app: &AppHandle,
    state: &DictationState,
    id: &str,
    control: &Control,
    failure: Option<String>,
) {
    state.update(app, id, |inner| {
        control.settled.store(true, Ordering::SeqCst);
        inner.snapshot.partial_text.clear();
        inner.snapshot.delivery.active = false;
        inner.snapshot.delivery.retry_countdown = false;
        if let Some(error) = failure.filter(|_| inner.snapshot.error.is_none()) {
            inner.snapshot.error = Some(SessionError::new("dictation_failed", error));
        }
        inner.snapshot.outcome = Some(flow::outcome(
            &inner.snapshot,
            control.cancel.load(Ordering::SeqCst),
        ));
        inner.snapshot.phase = Phase::Transcribing;
    });
    let (settings, privacy) = state
        .inner
        .lock()
        .map(|s| (s.settings.clone(), s.privacy))
        .unwrap_or_default();
    save_history(app, state, id, &settings, privacy);
    // Remove reservation only after the last storage operation has settled.
    state.update(app, id, |inner| {
        inner.snapshot.phase = if control.cancel.load(Ordering::SeqCst) {
            Phase::Cancelled
        } else if inner.snapshot.error.is_some() {
            Phase::Error
        } else {
            Phase::Completed
        };
        inner.active = None;
    });
    window::update(app, state, id, true);
}
