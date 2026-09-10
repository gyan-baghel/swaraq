//! Live dictation: stream speech to text and put it where the cursor is.
//!
//! Audio is captured natively (see [`crate::audio`]) and fed to the model in
//! this process — it never crosses the IPC boundary. Rust publishes session
//! snapshots; React temporarily formats, inserts, and saves completed results
//! through acknowledgement commands until backend finalization owns that work.
//!
//! Three threads are involved, and the split matters:
//!
//! - the **audio thread** owned by `cpal`, which must never block;
//! - a **worker thread** per session, which runs ONNX inference (tens of
//!   milliseconds a chunk — far too slow for the audio callback);
//! - the **main thread**, which starts and stops sessions.
//!
//! Only the **final** text is inserted. Streaming partials get revised as more
//! context arrives, and a keystroke sent to another application cannot be taken
//! back — so partials are display-only.

use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};

use parakeet_rs::{Nemotron, NemotronMode};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::audio::{Block, Capture};
use crate::diagnostics::Measurement;
use crate::insertion::{self, Capabilities, InsertError, InsertMethod};
use crate::session::{HistoryStatus, Mode, Outcome, Phase, SessionError, Snapshot};
use crate::transcribe::{is_installed, load_engine, model_dir, spec, Arch, Engine};

/// How a session turns audio into text.
///
/// Nemotron is cache-aware streaming, so chunks go straight in and partial text
/// comes back as the user speaks. TDT and Unified decode a finished utterance in
/// one pass, so their audio is buffered and transcribed at stop — no partials,
/// but the model still works rather than being unusable from the UI.
enum Decoder {
    Streaming(Box<parakeet_rs::Nemotron>),
    Buffered {
        engine: Box<Engine>,
        samples: Vec<f32>,
        language: String,
    },
}

impl Decoder {
    /// Feed a chunk. Returns newly decoded text, if this decoder produces any
    /// before the end of the utterance.
    fn push(&mut self, samples: &[f32]) -> Result<Option<String>, String> {
        match self {
            Decoder::Streaming(model) => model
                .transcribe_chunk(samples)
                .map(|t| if t.is_empty() { None } else { Some(t) })
                .map_err(|e| e.to_string()),
            Decoder::Buffered { samples: buf, .. } => {
                buf.extend_from_slice(samples);
                Ok(None)
            }
        }
    }

    /// Produce whatever remains once the audio has ended.
    fn finish(&mut self) -> Result<Option<String>, String> {
        match self {
            Decoder::Streaming(_) => Ok(None),
            Decoder::Buffered {
                engine,
                samples,
                language,
            } => {
                if samples.is_empty() {
                    return Ok(None);
                }
                let taken = std::mem::take(samples);
                engine.run(taken, language).map(Some)
            }
        }
    }
}

/// Observable state and capture controls are synchronized together. Workers never
/// hold this lock while decoding or joining another thread.
struct Running {
    audio_tx: Option<Sender<Block>>,
    text: Arc<Mutex<String>>,
    worker: std::thread::JoinHandle<Result<(), String>>,
}
#[derive(Default)]
struct SessionInner {
    snapshot: Snapshot,
    running: Option<Running>,
    last: String,
    // IDs only, retained for this process so delayed starts cannot replay.
    started: std::collections::HashSet<String>,
}
impl SessionInner {
    fn begin(&mut self, id: String, mode: Mode) -> Result<(), String> {
        if self.started.contains(&id) {
            return Err("session identity already used".into());
        }
        self.snapshot.begin(id.clone(), mode)?;
        self.started.insert(id);
        Ok(())
    }
}
#[derive(Clone)]
pub struct DictationState {
    inner: Arc<Mutex<SessionInner>>,
    capture: Arc<Capture>,
}
impl Default for DictationState {
    fn default() -> Self {
        Self {
            inner: Arc::new(Mutex::new(SessionInner::default())),
            capture: Arc::new(Capture::new()),
        }
    }
}
impl DictationState {
    fn update(
        &self,
        app: &AppHandle,
        change: impl FnOnce(&mut SessionInner) -> Result<(), String>,
    ) -> Result<Snapshot, String> {
        let (snapshot, changed) = {
            let mut inner = self.inner.lock().map_err(|_| "state poisoned")?;
            let revision = inner.snapshot.revision;
            change(&mut inner)?;
            (inner.snapshot.clone(), revision != inner.snapshot.revision)
        };
        if changed {
            crate::diagnostics::hud_event();
            let _ = app.emit("dictation-state", &snapshot);
        }
        Ok(snapshot)
    }
    fn fail(&self, app: &AppHandle, id: &str, code: &str, message: String) {
        let _ = self.update(app, |inner| {
            inner.snapshot.matches(id)?;
            if inner.snapshot.phase.terminal() {
                return Ok(());
            }
            self.capture.stop();
            inner.running.take();
            inner.snapshot.phase = Phase::Error;
            inner.snapshot.error = Some(SessionError::new(code, message));
            inner.snapshot.revision += 1;
            Ok(())
        });
    }
    fn live(&self, id: &str) -> bool {
        self.inner
            .lock()
            .map(|inner| {
                inner.snapshot.session_id.as_deref() == Some(id)
                    && matches!(inner.snapshot.phase, Phase::Listening | Phase::Transcribing)
            })
            .unwrap_or(false)
    }
    pub fn last_transcript(&self) -> String {
        self.inner
            .lock()
            .map(|inner| inner.last.clone())
            .unwrap_or_default()
    }
    pub fn shutdown(&self) {
        if let Ok(mut inner) = self.inner.lock() {
            self.capture.stop();
            inner.running.take();
            if !inner.snapshot.phase.terminal() {
                inner.snapshot.phase = Phase::Cancelled;
                inner.snapshot.outcome = Some(Outcome::Cancelled);
                inner.snapshot.revision += 1;
            }
        }
    }
}

#[tauri::command]
pub fn dictation_snapshot(state: State<'_, DictationState>) -> Result<Snapshot, String> {
    state
        .inner
        .lock()
        .map(|inner| inner.snapshot.clone())
        .map_err(|_| "state poisoned".into())
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct AudioLevel<'a> {
    session_id: &'a str,
    sequence: u64,
    level: f32,
}

#[tauri::command]
pub async fn dictation_start(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
    mode: Mode,
    model_id: String,
    language: String,
    device: Option<String>,
) -> Result<Snapshot, String> {
    crate::storage::run(app.clone(), |data| data.settings.require_ready())
        .await
        .map_err(|e| e.message)?;
    let startup = Measurement::start("capture.ready");
    let state = state.inner().clone();
    state.update(&app, |inner| inner.begin(session_id.clone(), mode))?;
    let result = start_capture(&app, &state, &session_id, model_id, language, device).await;
    match result {
        Ok(snapshot) => {
            startup.finish();
            Ok(snapshot)
        }
        Err(message) => {
            state.fail(&app, &session_id, "start_failed", message.clone());
            Err(message)
        }
    }
}

async fn start_capture(
    app: &AppHandle,
    state: &DictationState,
    id: &str,
    model_id: String,
    language: String,
    device: Option<String>,
) -> Result<Snapshot, String> {
    let m = spec(&model_id)?;
    if !is_installed(app, m) {
        return Err(format!("Model '{}' is not downloaded yet.", m.label));
    }
    let dir = model_dir(app, &model_id)?;
    let arch = m.arch;
    let decoder = tauri::async_runtime::spawn_blocking(move || {
        let loading = Measurement::start("model.load");
        let decoder = if arch == Arch::Nemotron {
            let mut model = Nemotron::from_pretrained(&dir, None).map_err(|e| e.to_string())?;
            if model.mode() == NemotronMode::Multilingual {
                model
                    .set_target_lang(&language)
                    .map_err(|e| e.to_string())?;
            }
            model.reset();
            Decoder::Streaming(Box::new(model))
        } else {
            Decoder::Buffered {
                engine: Box::new(load_engine(&dir, arch)?),
                samples: Vec::new(),
                language,
            }
        };
        loading.finish();
        Ok::<_, String>(decoder)
    })
    .await
    .map_err(|e| format!("could not start dictation: {e}"))??;

    state.update(app, |inner| {
        inner.snapshot.matches(id)?;
        if inner.snapshot.phase != Phase::Starting {
            return Err("startup was cancelled".into());
        }
        let (audio_tx, audio_rx) = mpsc::channel::<Block>();
        let text = Arc::new(Mutex::new(String::new()));
        let worker_text = text.clone();
        let worker_state = state.clone();
        let worker_app = app.clone();
        let worker_id = id.to_string();
        let worker = std::thread::Builder::new()
            .name("dictation-worker".into())
            .spawn(move || {
                let mut decoder = decoder;
                let mut sequence = 0;
                let mut last_audio = None::<std::time::Instant>;
                let result = (|| -> Result<(), String> {
                    while let Ok(block) = audio_rx.recv() {
                        if !worker_state.live(&worker_id) {
                            return Ok(());
                        }
                        if let Some(emitted) = decoder.push(&block.samples)? {
                            let partial = {
                                let mut text =
                                    worker_text.lock().map_err(|_| "transcript poisoned")?;
                                text.push_str(&emitted);
                                text.clone()
                            };
                            let _ = worker_state.update(&worker_app, |inner| {
                                inner.snapshot.matches(&worker_id)?;
                                if inner.snapshot.phase == Phase::Listening
                                    && inner.snapshot.partial_text != partial
                                {
                                    inner.snapshot.partial_text = partial;
                                    inner.snapshot.revision += 1;
                                }
                                Ok(())
                            });
                        }
                        let now = std::time::Instant::now();
                        if last_audio
                            .map(|at| now.duration_since(at).as_millis() >= 34)
                            .unwrap_or(true)
                        {
                            sequence += 1;
                            last_audio = Some(now);
                            let _ = worker_app.emit(
                                "dictation-audio-level",
                                AudioLevel {
                                    session_id: &worker_id,
                                    sequence,
                                    level: block.rms.clamp(0.0, 1.0),
                                },
                            );
                        }
                    }
                    if !worker_state.live(&worker_id) {
                        return Ok(());
                    }
                    if let Some(final_text) = decoder.finish()? {
                        worker_text
                            .lock()
                            .map_err(|_| "transcript poisoned")?
                            .push_str(&final_text);
                    }
                    Ok(())
                })();
                if let Err(message) = &result {
                    worker_state.fail(
                        &worker_app,
                        &worker_id,
                        "transcription_failed",
                        message.clone(),
                    );
                }
                result
            })
            .map_err(|e| format!("could not spawn dictation worker: {e}"))?;
        let sink_tx = audio_tx.clone();
        state.capture.start(
            device,
            Box::new(move |block| {
                let _ = sink_tx.send(block);
            }),
        )?;
        inner.running = Some(Running {
            audio_tx: Some(audio_tx),
            text,
            worker,
        });
        inner.snapshot.phase = Phase::Listening;
        inner.snapshot.revision += 1;
        Ok(())
    })
}

#[tauri::command]
pub async fn dictation_stop(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
) -> Result<String, String> {
    let finishing = Measurement::start("transcript.final");
    let state = state.inner().clone();
    let mut running = None;
    state.update(&app, |inner| {
        inner.snapshot.matches(&session_id)?;
        if inner.snapshot.phase != Phase::Listening {
            return Err("session is not listening".into());
        }
        state.capture.stop();
        running = inner.running.take();
        inner.snapshot.phase = Phase::Transcribing;
        inner.snapshot.revision += 1;
        Ok(())
    })?;
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut running = running.ok_or("no capture is running")?;
        running.audio_tx.take();
        running
            .worker
            .join()
            .map_err(|_| "transcription worker panicked")??;
        let text = running
            .text
            .lock()
            .map_err(|_| "transcript poisoned")?
            .trim()
            .to_string();
        Ok::<_, String>(text)
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|result| result);
    match result {
        Ok(text) => {
            state.update(&app, |inner| {
                inner.snapshot.matches(&session_id)?;
                if inner.snapshot.phase != Phase::Transcribing {
                    return Err("session no longer transcribing".into());
                }
                inner.snapshot.final_text = Some(text.clone());
                inner.snapshot.revision += 1;
                Ok(())
            })?;
            finishing.finish();
            Ok(text)
        }
        Err(message) => {
            state.fail(&app, &session_id, "transcription_failed", message.clone());
            Err(message)
        }
    }
}

// Temporary migration bridge: removed when finalization moves into the coordinator.
#[tauri::command]
pub fn dictation_prepare_result(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
    text: String,
) -> Result<Snapshot, String> {
    state.update(&app, |inner| {
        inner.snapshot.matches(&session_id)?;
        if inner.snapshot.final_text.is_none() {
            return Err("transcription has not finished".into());
        }
        inner.snapshot.prepare(text.clone())?;
        if !text.is_empty() {
            inner.last = text;
        }
        Ok(())
    })
}
#[tauri::command]
pub fn dictation_report_insertion(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
    error: Option<SessionError>,
) -> Result<Snapshot, String> {
    state.update(&app, |inner| {
        inner.snapshot.matches(&session_id)?;
        inner.snapshot.insertion(error)?;
        Ok(())
    })
}
#[tauri::command]
pub fn dictation_report_history(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
    status: HistoryStatus,
    error: Option<SessionError>,
) -> Result<Snapshot, String> {
    state.update(&app, |inner| {
        inner.snapshot.matches(&session_id)?;
        inner.snapshot.history(status, error)?;
        Ok(())
    })
}

/// Microphone names for the settings picker.
#[tauri::command]
pub fn audio_devices() -> Vec<String> {
    crate::audio::input_devices()
}

#[tauri::command]
pub fn microphone_test_start(
    app: AppHandle,
    state: State<'_, DictationState>,
    device: Option<String>,
) -> Result<(), String> {
    if !state
        .inner
        .lock()
        .map_err(|_| "state poisoned")?
        .snapshot
        .phase
        .terminal()
    {
        return Err("stop dictation before testing the microphone".into());
    }
    state.capture.start(
        device,
        Box::new(move |block| {
            let _ = app.emit("microphone-test-level", block.rms);
        }),
    )
}

#[tauri::command]
pub fn microphone_test_stop(state: State<'_, DictationState>) {
    state.capture.stop();
}

/// Discard a session without transcribing or inserting.
#[tauri::command]
pub fn dictation_cancel(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
) -> Result<Snapshot, String> {
    state.update(&app, |inner| {
        inner.snapshot.matches(&session_id)?;
        if inner.snapshot.phase.terminal() {
            return Ok(());
        }
        state.capture.stop();
        inner.running.take();
        inner.snapshot.phase = Phase::Cancelled;
        inner.snapshot.outcome = Some(Outcome::Cancelled);
        inner.snapshot.partial_text.clear();
        inner.snapshot.revision += 1;
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// Text insertion, exposed directly so the scratchpad can use it too
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn insertion_capabilities() -> Capabilities {
    insertion::detect().capabilities()
}

#[tauri::command]
pub async fn insert_text(text: String, method: InsertMethod) -> Result<(), InsertError> {
    let timing = Measurement::start("insertion");
    let result = insertion::detect().insert(&text, method).await;
    if result.is_ok() {
        timing.finish();
    }
    result
}

#[tauri::command]
pub async fn selected_text() -> Result<Option<String>, InsertError> {
    insertion::detect().selected_text().await
}

#[tauri::command]
pub async fn replace_selection(text: String) -> Result<(), InsertError> {
    insertion::detect().replace_selection(&text).await
}

/// Whether Swaraq is set to launch at login.
#[tauri::command]
pub fn autostart_enabled(app: AppHandle) -> bool {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().unwrap_or(false)
}

/// Turn launch-at-login on or off.
///
/// Off by default and only ever changed from Settings: a background process
/// holding a keyboard-read grant should not add itself to login unasked.
#[tauri::command]
pub fn set_autostart(app: AppHandle, enabled: bool) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    let manager = app.autolaunch();
    let result = if enabled {
        manager.enable()
    } else {
        manager.disable()
    };
    result.map_err(|e| format!("could not change the launch-at-login setting: {e}"))?;
    Ok(manager.is_enabled().unwrap_or(enabled))
}

// ---------------------------------------------------------------------------
// One-time input access (Linux)
// ---------------------------------------------------------------------------

/// What, if anything, is blocking us from typing into other windows.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn input_access_status() -> crate::insertion::setup::UinputStatus {
    crate::insertion::setup::status()
}

/// Perform the one-time grant, behind a single polkit prompt.
///
/// Blocking: `pkexec` shows a dialog and waits for the user, which can take as
/// long as they need.
#[cfg(target_os = "linux")]
#[tauri::command]
pub async fn grant_input_access() -> Result<crate::insertion::setup::UinputStatus, String> {
    tauri::async_runtime::spawn_blocking(crate::insertion::setup::grant_access)
        .await
        .map_err(|e| format!("setup task failed: {e}"))?
}

/// The exact script the user is asked to authorise, so the UI can show it
/// before prompting rather than asking for a password on trust.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn input_access_script() -> String {
    crate::insertion::setup::setup_script()
}

// Windows and macOS need no equivalent: input simulation is granted through
// system privacy settings, not a device node.
#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn input_access_status() -> Option<()> {
    None
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub async fn grant_input_access() -> Result<Option<()>, String> {
    Ok(None)
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn input_access_script() -> String {
    String::new()
}

#[cfg(test)]
mod session_identity_tests {
    use super::*;

    #[test]
    fn an_old_start_cannot_replay_after_a_newer_session() {
        let mut inner = SessionInner::default();
        inner.begin("a".into(), Mode::Dictation).unwrap();
        inner.snapshot.phase = Phase::Cancelled;
        inner.begin("b".into(), Mode::Dictation).unwrap();
        inner.snapshot.phase = Phase::Completed;
        assert!(inner.begin("a".into(), Mode::Dictation).is_err());
        assert_eq!(inner.snapshot.session_id.as_deref(), Some("b"));
    }
}
