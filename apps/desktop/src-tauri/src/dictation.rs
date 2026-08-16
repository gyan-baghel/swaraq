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

use crate::audio::{Block, Capture, Endpoint, Endpointer, VadConfig};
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
}

impl Default for DictationState {
    fn default() -> Self {
        Self {
            running: Arc::new(Mutex::new(None)),
            capture: Arc::new(Capture::new()),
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
    let (decoder, endpointer) = tauri::async_runtime::spawn_blocking(move || {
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
        let endpointer = Endpointer::new(VadConfig::default())?;
        Ok::<_, String>((decoder, endpointer))
    })
    .await
    .map_err(|e| format!("could not start dictation: {e}"))??;

    let text = Arc::new(Mutex::new(String::new()));
    let (audio_tx, audio_rx) = mpsc::channel::<Block>();

    let worker_text = Arc::clone(&text);
    let worker_state = state.clone();
    let worker = std::thread::Builder::new()
        .name("dictation-worker".into())
        .spawn(move || {
            let mut decoder = decoder;
            let mut endpointer = endpointer;
            let streams = decoder.streams();

            // Ends when the sender is dropped, i.e. when the session stops.
            while let Ok(block) = audio_rx.recv() {
                let finished = matches!(endpointer.push(&block.samples), Endpoint::Finished);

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

                if finished {
                    // Trailing silence: tell the frontend to finish so the
                    // normal stop path runs, including insertion.
                    let _ = app_for_worker.emit("dictation-auto-stop", ());
                    // Stop pulling audio; the frontend's stop call does the rest.
                    worker_state.capture.stop();
                }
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

// ---------------------------------------------------------------------------
// Global hotkey
// ---------------------------------------------------------------------------

/// GNOME stores custom shortcuts as a list of dconf paths, each holding a
/// name/command/binding triple. We claim one fixed slot.
const GNOME_KEYBINDING_PATH: &str =
    "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/whisper-dictation/";
const GNOME_MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
const GNOME_CUSTOM_KEYBINDING: &str =
    "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";

/// Parse the GVariant string array `gsettings` prints.
///
/// An empty array comes back as `@as []` — the type-annotated form — not `[]`,
/// so the `@as` prefix has to be stripped before the brackets or it parses as
/// a member.
fn parse_gvariant_list(current: &str) -> Vec<String> {
    current
        .trim()
        .trim_start_matches("@as")
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .split(',')
        .map(|s| s.trim().trim_matches('\'').trim_matches('"').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

fn format_gvariant_list(items: &[String]) -> String {
    if items.is_empty() {
        // Round-trips through gsettings; a bare `[]` is rejected as untyped.
        return "@as []".to_string();
    }
    format!(
        "[{}]",
        items
            .iter()
            .map(|p| format!("'{p}'"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// Build the new value for the `custom-keybindings` list.
///
/// Our path is added if absent and left alone otherwise, so installing twice
/// does not create duplicates. Pure, so it can be tested without touching the
/// user's real settings.
pub(crate) fn add_to_keybinding_list(current: &str, path: &str) -> String {
    let mut next = parse_gvariant_list(current);
    if !next.iter().any(|p| p == path) {
        next.push(path.to_string());
    }
    format_gvariant_list(&next)
}

pub(crate) fn remove_from_keybinding_list(current: &str, path: &str) -> String {
    let kept: Vec<String> = parse_gvariant_list(current)
        .into_iter()
        .filter(|s| s != path)
        .collect();
    format_gvariant_list(&kept)
}

/// The command GNOME runs when the shortcut is pressed.
///
/// Pinging the running app over D-Bus is the fast path — `tauri-plugin-
/// single-instance` already listens on `org.SingleInstance.DBus`, so this costs
/// milliseconds. Launching the binary instead would boot a whole second Tauri
/// process (GTK, webview, the lot) just to forward one keystroke, which is far
/// too slow to sit in front of a dictation hotkey.
///
/// The binary launch is kept as a fallback for when the app is not running, so
/// the shortcut also starts it.
pub(crate) fn toggle_command(exe: &str, identifier: &str) -> String {
    let name = format!("{identifier}.SingleInstance");
    let path = format!("/{}", name.replace('.', "/").replace('-', "_"));
    format!(
        "sh -c \"gdbus call --session --dest {name} --object-path {path} \
         --method org.SingleInstance.DBus.ExecuteCallback \
         '[\\\"{TOGGLE_ARG}\\\"]' / >/dev/null 2>&1 || exec '{exe}' {TOGGLE_ARG}\""
    )
}

/// Must match `TOGGLE_FLAG` in `lib.rs`.
const TOGGLE_ARG: &str = "--toggle-dictation";

#[cfg(target_os = "linux")]
fn gsettings(args: &[&str]) -> Result<String, String> {
    let output = std::process::Command::new("gsettings")
        .args(args)
        .output()
        .map_err(|e| format!("could not run gsettings: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Register a system-wide shortcut.
///
/// On GNOME Wayland neither `tauri-plugin-global-shortcut` (which grabs via
/// X11) nor the `GlobalShortcuts` portal (absent before GNOME 47) can do this,
/// so we install a GNOME custom keybinding that re-launches our own binary with
/// `--toggle-dictation`; `tauri-plugin-single-instance` routes that to the
/// running process.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn install_global_shortcut(app: AppHandle, accelerator: String) -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot locate own binary: {e}"))?
        .to_string_lossy()
        .into_owned();
    let command = toggle_command(&exe, &app.config().identifier);

    let current = gsettings(&["get", GNOME_MEDIA_KEYS, "custom-keybindings"])?;
    let next = add_to_keybinding_list(&current, GNOME_KEYBINDING_PATH);
    gsettings(&["set", GNOME_MEDIA_KEYS, "custom-keybindings", &next])?;

    let schema = format!("{GNOME_CUSTOM_KEYBINDING}:{GNOME_KEYBINDING_PATH}");
    gsettings(&["set", &schema, "name", "Whisper dictation"])?;
    gsettings(&["set", &schema, "command", &command])?;
    gsettings(&["set", &schema, "binding", &accelerator])?;
    Ok(())
}

#[cfg(target_os = "linux")]
#[tauri::command]
pub fn remove_global_shortcut() -> Result<(), String> {
    let current = gsettings(&["get", GNOME_MEDIA_KEYS, "custom-keybindings"])?;
    let next = remove_from_keybinding_list(&current, GNOME_KEYBINDING_PATH);
    gsettings(&["set", GNOME_MEDIA_KEYS, "custom-keybindings", &next])?;
    Ok(())
}

/// The accelerator currently bound, if our shortcut is installed.
#[cfg(target_os = "linux")]
#[tauri::command]
pub fn global_shortcut_status() -> Result<Option<String>, String> {
    let current = gsettings(&["get", GNOME_MEDIA_KEYS, "custom-keybindings"])?;
    if !current.contains(GNOME_KEYBINDING_PATH) {
        return Ok(None);
    }
    let schema = format!("{GNOME_CUSTOM_KEYBINDING}:{GNOME_KEYBINDING_PATH}");
    let binding = gsettings(&["get", &schema, "binding"])?;
    Ok(Some(binding.trim_matches('\'').to_string()))
}

// On Windows and macOS `tauri-plugin-global-shortcut` works normally, so the
// hotkey is registered there in `lib.rs` and these become no-ops.
#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn install_global_shortcut(_accelerator: String) -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn remove_global_shortcut() -> Result<(), String> {
    Ok(())
}

#[cfg(not(target_os = "linux"))]
#[tauri::command]
pub fn global_shortcut_status() -> Result<Option<String>, String> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = GNOME_KEYBINDING_PATH;

    #[test]
    fn adds_to_an_empty_list() {
        assert_eq!(add_to_keybinding_list("@as []", P), format!("['{P}']"));
    }

    #[test]
    fn preserves_other_peoples_shortcuts() {
        let current = "['/org/gnome/other/', '/org/gnome/another/']";
        let next = add_to_keybinding_list(current, P);
        assert!(next.contains("/org/gnome/other/"));
        assert!(next.contains("/org/gnome/another/"));
        assert!(next.contains(P));
    }

    #[test]
    fn installing_twice_does_not_duplicate() {
        let once = add_to_keybinding_list("@as []", P);
        let twice = add_to_keybinding_list(&once, P);
        assert_eq!(once, twice);
    }

    #[test]
    fn removal_leaves_others_intact() {
        let current = format!("['/org/gnome/other/', '{P}']");
        let next = remove_from_keybinding_list(&current, P);
        assert!(next.contains("/org/gnome/other/"));
        assert!(!next.contains(P));
    }

    #[test]
    fn removing_when_absent_is_a_no_op() {
        assert_eq!(remove_from_keybinding_list("@as []", P), "@as []");
    }

    #[test]
    fn removing_the_last_entry_yields_a_typed_empty_array() {
        // gsettings rejects a bare `[]` as untyped, so emptying the list has to
        // produce `@as []` or the write fails.
        let one = format!("['{P}']");
        assert_eq!(remove_from_keybinding_list(&one, P), "@as []");
    }

    #[test]
    fn the_shortcut_pings_dbus_before_launching_anything() {
        let cmd = toggle_command("/opt/whisper/desktop", "com.gyanendra.whisper");
        // Fast path first: a running app must be reached over D-Bus rather than
        // by booting a second Tauri process.
        let dbus = cmd.find("gdbus call").expect("no dbus call");
        let launch = cmd.find("exec").expect("no fallback launch");
        assert!(dbus < launch, "dbus ping must precede the fallback");
        assert!(cmd.contains("--dest com.gyanendra.whisper.SingleInstance"));
        assert!(cmd.contains("--object-path /com/gyanendra/whisper/SingleInstance"));
        assert!(cmd.contains("org.SingleInstance.DBus.ExecuteCallback"));
        assert!(cmd.contains("/opt/whisper/desktop"));
    }

    #[test]
    fn dbus_path_mangles_dots_and_dashes_like_the_plugin_does() {
        // The plugin builds its path with `.` -> `/` and `-` -> `_`; a mismatch
        // here means the ping silently misses and every press cold-starts.
        let cmd = toggle_command("/x", "com.my-app.thing");
        assert!(cmd.contains("--object-path /com/my_app/thing/SingleInstance"));
    }

    #[test]
    fn the_gnome_empty_form_parses_as_empty() {
        assert!(parse_gvariant_list("@as []").is_empty());
        assert!(parse_gvariant_list("[]").is_empty());
    }
}
