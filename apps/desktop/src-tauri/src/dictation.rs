//! Live dictation: stream speech to text and put it where the cursor is.
//!
//! Audio is captured natively (see [`crate::audio`]) and fed to the model in
//! this process — it never crosses the IPC boundary. The frontend only renders
//! what it is told over the `dictation-state` event.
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
use crate::insertion::{self, Capabilities, InsertError, InsertMethod};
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

    fn streams(&self) -> bool {
        matches!(self, Decoder::Streaming(_))
    }
}

/// What the HUD renders. Mirrors `HudState` in `src/windows/Hud.tsx`.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HudState {
    pub phase: &'static str,
    pub text: String,
    pub level: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

fn emit_hud(app: &AppHandle, state: HudState) {
    let _ = app.emit("dictation-state", state);
}

/// A running session: the worker owns the model, this owns the controls.
struct Running {
    /// Dropping this ends the worker loop.
    audio_tx: Option<Sender<Block>>,
    /// Transcript so far, shared with the worker.
    text: Arc<Mutex<String>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

#[derive(Clone)]
pub struct DictationState {
    running: Arc<Mutex<Option<Running>>>,
    capture: Arc<Capture>,
    /// Kept so the tray can offer "Copy last transcript" with the window shut.
    last: Arc<Mutex<String>>,
}

impl DictationState {
    /// The most recent finished transcript, or empty if there has not been one.
    pub fn last_transcript(&self) -> String {
        self.last.lock().map(|t| t.clone()).unwrap_or_default()
    }

    /// Release the microphone and abandon any session in flight.
    ///
    /// Called on the way out: `AppHandle::exit` does not unwind detached
    /// threads, so the capture device has to be told explicitly or it outlives
    /// the process it belongs to.
    pub fn shutdown(&self) {
        self.capture.stop();
        if let Ok(mut slot) = self.running.lock() {
            if let Some(mut running) = slot.take() {
                running.audio_tx.take();
            }
        }
    }
}

impl Default for DictationState {
    fn default() -> Self {
        Self {
            running: Arc::new(Mutex::new(None)),
            capture: Arc::new(Capture::new()),
            last: Arc::new(Mutex::new(String::new())),
        }
    }
}

/// Begin a dictation session with the given model.
///
/// The model is loaded before capture starts: a Nemotron checkpoint takes
/// around three seconds to load, and paying that while the user is already
/// talking would clip the start of the utterance.
#[tauri::command]
pub async fn dictation_start(
    app: AppHandle,
    state: State<'_, DictationState>,
    model_id: String,
    language: String,
    device: Option<String>,
) -> Result<(), String> {
    let m = spec(&model_id)?;
    if !is_installed(&app, m) {
        return Err(format!("Model '{}' is not downloaded yet.", m.label));
    }
    let dir = model_dir(&app, &model_id)?;
    let state = state.inner().clone();

    // Refuse rather than silently replacing a live session; two models resident
    // at once is over a gigabyte.
    if state
        .running
        .lock()
        .map_err(|_| "state poisoned")?
        .is_some()
    {
        return Err("dictation is already running".into());
    }

    let app_for_worker = app.clone();
    let arch = m.arch;
    let decoder = tauri::async_runtime::spawn_blocking(move || {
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
        Ok::<_, String>(decoder)
    })
    .await
    .map_err(|e| format!("could not start dictation: {e}"))??;

    let text = Arc::new(Mutex::new(String::new()));
    let (audio_tx, audio_rx) = mpsc::channel::<Block>();

    let worker_text = Arc::clone(&text);
    let worker = std::thread::Builder::new()
        .name("dictation-worker".into())
        .spawn(move || {
            let mut decoder = decoder;
            let streams = decoder.streams();

            // Ends when the sender is dropped, i.e. when the session stops.
            while let Ok(block) = audio_rx.recv() {
                match decoder.push(&block.samples) {
                    Ok(Some(emitted)) => {
                        if let Ok(mut t) = worker_text.lock() {
                            t.push_str(&emitted);
                        }
                    }
                    Ok(None) => {}
                    Err(e) => {
                        emit_hud(
                            &app_for_worker,
                            HudState {
                                phase: "error",
                                text: String::new(),
                                level: 0.0,
                                message: Some(e.to_string()),
                            },
                        );
                        break;
                    }
                }

                // A buffered decoder has nothing to show yet; sending its empty
                // string would blank the HUD on every block.
                let snapshot = if streams {
                    worker_text.lock().map(|t| t.clone()).unwrap_or_default()
                } else {
                    String::new()
                };
                emit_hud(
                    &app_for_worker,
                    HudState {
                        phase: "listening",
                        text: snapshot,
                        level: block.rms,
                        message: None,
                    },
                );
            }

            // The audio has ended. A buffered decoder does all its work here.
            match decoder.finish() {
                Ok(Some(text)) => {
                    if let Ok(mut t) = worker_text.lock() {
                        t.push_str(&text);
                    }
                }
                Ok(None) => {}
                Err(e) => emit_hud(
                    &app_for_worker,
                    HudState {
                        phase: "error",
                        text: String::new(),
                        level: 0.0,
                        message: Some(e),
                    },
                ),
            }
        })
        .map_err(|e| format!("could not spawn the dictation worker: {e}"))?;

    // The sink runs on the audio thread: hand the block straight to the worker
    // and return. A failed send means the session already ended.
    let sink_tx = audio_tx.clone();
    state.capture.start(
        device,
        Box::new(move |block| {
            let _ = sink_tx.send(block);
        }),
    )?;

    *state.running.lock().map_err(|_| "state poisoned")? = Some(Running {
        audio_tx: Some(audio_tx),
        text,
        worker: Some(worker),
    });

    emit_hud(
        &app,
        HudState {
            phase: "listening",
            text: String::new(),
            level: 0.0,
            message: None,
        },
    );
    Ok(())
}

/// End the session and optionally insert the result at the cursor.
///
/// Returns the final text either way, so the caller can display it even when
/// insertion was declined or unavailable.
#[tauri::command]
pub async fn dictation_stop(
    app: AppHandle,
    state: State<'_, DictationState>,
    insert: bool,
    method: InsertMethod,
) -> Result<String, String> {
    let state = state.inner().clone();
    emit_hud(
        &app,
        HudState {
            phase: "transcribing",
            text: String::new(),
            level: 0.0,
            message: None,
        },
    );

    let text = tauri::async_runtime::spawn_blocking(move || {
        state.capture.stop();

        let mut slot = state
            .running
            .lock()
            .map_err(|_| "state poisoned".to_string())?;
        let Some(mut running) = slot.take() else {
            return Err("no dictation session is running".to_string());
        };

        // Dropping the sender ends the worker loop once it has drained the
        // audio still queued — which is how the tail of the utterance gets
        // transcribed rather than discarded.
        running.audio_tx.take();
        if let Some(worker) = running.worker.take() {
            let _ = worker.join();
        }
        let text = running.text.lock().map(|t| t.clone()).unwrap_or_default();
        Ok::<_, String>(text)
    })
    .await
    .map_err(|e| format!("could not stop dictation: {e}"))??;

    let text = text.trim().to_string();
    if !text.is_empty() {
        if let Ok(mut last) = state.last.lock() {
            *last = text.clone();
        }
    }
    if insert && !text.is_empty() {
        insertion::detect()
            .insert(&text, method)
            .await
            .map_err(|e| e.to_string())?;
    }

    emit_hud(
        &app,
        HudState {
            phase: "inserted",
            text: text.clone(),
            level: 0.0,
            message: if text.is_empty() {
                Some("No speech detected".into())
            } else {
                None
            },
        },
    );
    Ok(text)
}

/// Microphone names for the settings picker.
#[tauri::command]
pub fn audio_devices() -> Vec<String> {
    crate::audio::input_devices()
}

#[tauri::command]
pub fn microphone_test_start(app: AppHandle, state: State<'_, DictationState>, device: Option<String>) -> Result<(), String> {
    if state.running.lock().map_err(|_| "state poisoned")?.is_some() {
        return Err("stop dictation before testing the microphone".into());
    }
    state.capture.start(device, Box::new(move |block| {
        let _ = app.emit("microphone-test-level", block.rms);
    }))
}

#[tauri::command]
pub fn microphone_test_stop(state: State<'_, DictationState>) {
    state.capture.stop();
}

/// Discard a session without transcribing or inserting.
#[tauri::command]
pub fn dictation_cancel(state: State<'_, DictationState>) {
    state.capture.stop();
    if let Ok(mut slot) = state.running.lock() {
        if let Some(mut running) = slot.take() {
            // Drop the sender so the worker exits, but do not join: cancel is
            // called from error paths where blocking the caller is unhelpful,
            // and the worker will finish on its own.
            running.audio_tx.take();
        }
    }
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
    insertion::detect().insert(&text, method).await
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
