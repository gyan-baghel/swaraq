//! Backend-owned dictation. Webviews submit intent and render revisioned state.
mod commands;
mod decoder;
pub(crate) mod delivery;
mod endpoint;
mod flow;
mod formatting;
mod window;
mod worker;
use crate::audio::{Block, Capture};
use crate::insertion::{self, Capabilities, InsertMethod};
use crate::session::{HistoryStatus, Mode, Outcome, Phase, SessionError, Snapshot};
pub use commands::*;
use decoder::Decode;
use serde_json::{json, Value};
use std::sync::{
    atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
    mpsc, Arc, Mutex,
};
use tauri::{AppHandle, Emitter, Manager, State};
use worker::{complete, deliver, run_session};

#[derive(Default)]
struct Control {
    stop: AtomicBool,
    settled: AtomicBool,
    cancel: AtomicBool,
    overflow: AtomicBool,
    capture_failed: AtomicBool,
    queued: AtomicUsize,
}
struct Active {
    control: Arc<Control>,
    worker: Option<std::thread::JoinHandle<()>>,
}
#[derive(Default)]
struct SessionInner {
    snapshot: Snapshot,
    active: Option<Active>,
    last: String,
    show_hud: bool,
    settings: Value,
    privacy: u64,
    started: std::collections::HashSet<String>,
    shutting_down: bool,
    microphone_test: bool,
}
impl SessionInner {
    fn reserve(
        &mut self,
        id: String,
        mode: Mode,
        settings: &Value,
        privacy: u64,
        control: Arc<Control>,
        can_live: bool,
    ) -> Result<bool, String> {
        if self.shutting_down || self.microphone_test || self.active.is_some() {
            return Err("A session or microphone test is still active".into());
        }
        if self.started.contains(&id) {
            return Err("Session identity already used".into());
        }
        self.snapshot.begin(id.clone(), mode)?;
        self.started.insert(id);
        self.settings = settings.clone();
        self.privacy = privacy;
        self.show_hud = mode == Mode::Dictation && settings["showHud"] == true;
        self.snapshot.requested_delivery = settings["deliveryMode"]
            .as_str()
            .unwrap_or("final-on-stop")
            .into();
        let live = mode == Mode::Dictation
            && self.snapshot.requested_delivery == "live-phrases"
            && can_live;
        self.snapshot.applied_delivery = if live {
            "live-phrases"
        } else {
            "final-on-stop"
        }
        .into();
        self.active = Some(Active {
            control,
            worker: None,
        });
        Ok(live)
    }
}
impl Control {
    // Call under the session lock to serialize this with terminal settlement.
    fn request(&self, cancel: bool) -> bool {
        if self.settled.load(Ordering::SeqCst) {
            return false;
        }
        let was_stopped = self.stop.swap(true, Ordering::SeqCst);
        let was_cancelled = if cancel {
            self.cancel.swap(true, Ordering::SeqCst)
        } else {
            true
        };
        !was_stopped || !was_cancelled
    }
    fn admit(&self, count: usize) -> bool {
        if self
            .queued
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                n.checked_add(count).filter(|&n| n <= endpoint::RATE * 30)
            })
            .is_ok()
        {
            return true;
        }
        self.overflow.store(true, Ordering::SeqCst);
        self.stop.store(true, Ordering::SeqCst);
        false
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
    fn update(&self, app: &AppHandle, id: &str, change: impl FnOnce(&mut SessionInner)) {
        let snapshot = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            if inner.snapshot.session_id.as_deref() != Some(id) {
                return;
            }
            change(&mut inner);
            inner.snapshot.revision += 1;
            inner.snapshot.clone()
        };
        let _ = app.emit("dictation-state", &snapshot);
    }
    fn snapshot(&self) -> Result<Snapshot, String> {
        self.inner
            .lock()
            .map(|s| s.snapshot.clone())
            .map_err(|_| "Session state unavailable".into())
    }
    pub fn last_transcript(&self) -> String {
        self.inner
            .lock()
            .map(|s| s.last.clone())
            .unwrap_or_default()
    }
    pub fn shutdown(&self) {
        let worker = {
            let Ok(mut inner) = self.inner.lock() else {
                return;
            };
            inner.shutting_down = true;
            inner.active.as_mut().and_then(|active| {
                if !active.control.settled.load(Ordering::SeqCst) {
                    active.control.cancel.store(true, Ordering::SeqCst);
                }
                active.control.stop.store(true, Ordering::SeqCst);
                active.worker.take()
            })
        };
        // Call from the shutdown worker, never while holding the session lock.
        if let Some(worker) = worker {
            let _ = worker.join();
        }
        self.capture.stop();
    }
}
#[tauri::command]
pub fn dictation_snapshot(state: State<'_, DictationState>) -> Result<Snapshot, String> {
    state.snapshot()
}
#[tauri::command]
pub async fn dictation_live_capability(app: AppHandle) -> Result<delivery::LiveCapability, String> {
    let handle = app.clone();
    crate::storage::run(app, move |data| {
        data.settings.require_ready()?;
        Ok(delivery::capability(&handle, &data.settings.snapshot.value))
    })
    .await
    .map_err(|e| e.message)
}
#[tauri::command]
pub async fn dictation_start(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
    mode: Mode,
) -> Result<Snapshot, String> {
    start(app, state.inner().clone(), session_id, mode).await
}
async fn start(
    app: AppHandle,
    state: DictationState,
    id: String,
    mode: Mode,
) -> Result<Snapshot, String> {
    let handle = app.clone();
    let (settings, privacy, capability) = crate::storage::run(app.clone(), move |data| {
        data.settings.require_ready()?;
        Ok((
            data.settings.snapshot.value.clone(),
            data.privacy_generation,
            delivery::capability(&handle, &data.settings.snapshot.value),
        ))
    })
    .await
    .map_err(|e| e.message)?;
    let control = Arc::new(Control {
        ..Default::default()
    });
    let launched = (|| -> Result<Snapshot, String> {
        let mut inner = state
            .inner
            .lock()
            .map_err(|_| "Session state unavailable")?;
        let live = inner.reserve(
            id.clone(),
            mode,
            &settings,
            privacy,
            control.clone(),
            capability.available,
        )?;
        inner.snapshot.delivery_fallback = (inner.snapshot.requested_delivery == "live-phrases"
            && !live
            && mode == Mode::Dictation)
            .then(|| SessionError::new(capability.code, capability.reason));
        let worker_state = state.clone();
        let worker_app = app.clone();
        let worker_id = id.clone();
        // Hold reservation until the JoinHandle is attached; cleanup cannot race startup.
        let worker = std::thread::Builder::new()
            .name("dictation-session".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    run_session(
                        &worker_app,
                        &worker_state,
                        &worker_id,
                        &settings,
                        privacy,
                        &control,
                        live,
                        mode,
                    )
                }));
                worker_state.capture.stop();
                if result.is_err() {
                    worker_state.update(&worker_app, &worker_id, |inner| {
                        inner.snapshot.delivery.uncertain |= inner.snapshot.delivery.active
                    });
                }
                let error = match result {
                    Ok(result) => result.err(),
                    Err(_) => Some("Dictation worker panicked; delivery may be uncertain".into()),
                };
                complete(&worker_app, &worker_state, &worker_id, &control, error);
            })
            .map_err(|e| {
                inner.active = None;
                inner.snapshot.phase = Phase::Error;
                inner.snapshot.error = Some(SessionError::new("startup_failed", e.to_string()));
                inner.snapshot.revision += 1;
                e.to_string()
            })?;
        inner.active.as_mut().unwrap().worker = Some(worker);
        Ok(inner.snapshot.clone())
    })();
    let snapshot = match launched {
        Ok(snapshot) => snapshot,
        Err(error) => {
            if let Ok(snapshot) = state.snapshot() {
                if snapshot.session_id.as_deref() == Some(&id) {
                    let _ = app.emit("dictation-state", snapshot);
                }
            }
            return Err(error);
        }
    };
    let _ = app.emit("dictation-state", &snapshot);
    window::update(&app, &state, &id, false);
    Ok(snapshot)
}
fn request(
    state: &DictationState,
    app: &AppHandle,
    id: &str,
    cancel: bool,
) -> Result<Snapshot, String> {
    {
        let inner = state
            .inner
            .lock()
            .map_err(|_| "Session state unavailable")?;
        inner.snapshot.matches(id)?;
        if let Some(active) = &inner.active {
            if !active.control.request(cancel) {
                return Ok(inner.snapshot.clone());
            }
        } else {
            return Ok(inner.snapshot.clone());
        }
    }
    state.update(app, id, |inner| {
        if inner.snapshot.phase == Phase::Listening {
            inner.snapshot.phase = Phase::Transcribing;
        }
    });
    state.snapshot()
}
#[tauri::command]
pub fn dictation_stop(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
) -> Result<Snapshot, String> {
    request(&state, &app, &session_id, false)
}
#[tauri::command]
pub fn dictation_cancel(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
) -> Result<Snapshot, String> {
    request(&state, &app, &session_id, true)
}

#[tauri::command]
pub fn dictation_copy(
    state: State<'_, DictationState>,
    session_id: String,
    remaining: bool,
) -> Result<(), String> {
    let snapshot = state.snapshot()?;
    snapshot.matches(&session_id)?;
    if remaining && snapshot.delivery.uncertain {
        return Err(
            "Delivery is uncertain; copy the full text and review the receiving app".into(),
        );
    }
    let text: String = snapshot
        .final_text
        .unwrap_or_default()
        .chars()
        .skip(if remaining {
            snapshot.delivery.emitted_chars
        } else {
            0
        })
        .collect();
    if text.is_empty() {
        return Err("No transcript text is available to copy".into());
    }
    insertion::paste::copy_only(&text).map_err(|e| e.to_string())
}
#[tauri::command]
pub fn dictation_retry_insertion(
    app: AppHandle,
    state: State<'_, DictationState>,
    session_id: String,
) -> Result<Snapshot, String> {
    let mut inner = state
        .inner
        .lock()
        .map_err(|_| "Session state unavailable")?;
    inner.snapshot.matches(&session_id)?;
    if inner.active.is_some()
        || inner.shutting_down
        || inner.snapshot.delivery.uncertain
        || inner.snapshot.mode != Mode::Dictation
    {
        return Err("Cannot safely retry this delivery".into());
    }
    if inner
        .snapshot
        .final_text
        .as_deref()
        .unwrap_or("")
        .chars()
        .count()
        <= inner.snapshot.delivery.emitted_chars
    {
        return Err("No uninserted text remains".into());
    }
    let control = Arc::new(Control {
        ..Default::default()
    });
    let flags = control.clone();
    let settings = inner.settings.clone();
    let worker_state = state.inner().clone();
    let id = session_id.clone();
    let handle = app.clone();
    inner.snapshot.phase = Phase::Inserting;
    inner.snapshot.delivery.retry_countdown = true;
    inner.snapshot.revision += 1;
    let previous = inner.snapshot.clone();
    let worker = std::thread::Builder::new()
        .name("dictation-retry".into())
        .spawn(move || {
            for _ in 0..30 {
                if flags.cancel.load(Ordering::SeqCst) {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            worker_state.update(&handle, &id, |inner| {
                inner.snapshot.delivery.retry_countdown = false
            });
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                deliver(&handle, &worker_state, &id, &settings, &flags)
            }));
            let error = match result {
                Ok(result) => result.err(),
                Err(_) => {
                    worker_state.update(&handle, &id, |inner| {
                        inner.snapshot.delivery.uncertain |= inner.snapshot.delivery.active
                    });
                    Some("Insertion worker failed; delivery may be uncertain".into())
                }
            };
            complete(&handle, &worker_state, &id, &flags, error);
        })
        .map_err(|e| {
            inner.snapshot = previous;
            inner.snapshot.phase = Phase::Error;
            inner.snapshot.delivery.retry_countdown = false;
            e.to_string()
        })?;
    inner.active = Some(Active {
        control,
        worker: Some(worker),
    });
    let snapshot = inner.snapshot.clone();
    drop(inner);
    let _ = app.emit("dictation-state", &snapshot);
    Ok(snapshot)
}

#[cfg(target_os = "linux")]
pub async fn shortcut(app: AppHandle, pressed: bool) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let state = app.state::<DictationState>().inner().clone();
    if pressed {
        let id = format!("native-{}", NEXT.fetch_add(1, Ordering::SeqCst));
        if let Err(error) = start(app.clone(), state, id, Mode::Dictation).await {
            eprintln!("swaraq: shortcut start failed: {error}");
        }
    } else if let Ok(snapshot) = state.snapshot() {
        if let Some(id) = snapshot.session_id {
            let _ = request(&state, &app, &id, false);
        }
    }
}

/// Storage retry/deletion can change history status without replaying a session.
pub(crate) fn history_changed(app: &AppHandle, history: &crate::storage::Snapshot) {
    if !history.ready {
        return;
    }
    let Some(state) = app.try_state::<DictationState>() else {
        return;
    };
    let Ok(snapshot) = state.snapshot() else {
        return;
    };
    let Some(id) = snapshot.session_id else {
        return;
    };
    let Some(text) = snapshot.final_text.filter(|s| !s.is_empty()) else {
        return;
    };
    let record = history
        .value
        .as_array()
        .and_then(|entries| entries.iter().find(|entry| entry["id"] == id));
    let status = if history.persistence != "saved" {
        crate::session::HistoryState {
            status: HistoryStatus::Failed,
            error: Some(SessionError::new(
                "history_save_failed",
                history
                    .error
                    .as_ref()
                    .map(|e| e.message.clone())
                    .unwrap_or("History not saved".into()),
            )),
        }
    } else if record.is_none() {
        crate::session::HistoryState {
            status: HistoryStatus::NotRequested,
            error: None,
        }
    } else if record.is_some_and(|entry| entry["text"] == text) {
        crate::session::HistoryState {
            status: HistoryStatus::Saved,
            error: None,
        }
    } else {
        return;
    };
    if snapshot.history != status {
        state.update(app, &id, |inner| {
            if inner.snapshot.final_text.as_deref() == Some(&text) {
                inner.snapshot.history = status;
            }
        });
    }
}
