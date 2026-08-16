//! Live dictation: stream speech to text and put it where the cursor is.
//!
//! Distinct from the batch [`crate::transcribe::transcribe`] command, which
//! still backs the in-app scratchpad. Here audio is fed in as it is captured so
//! partial text can be shown while the user is still talking.
//!
//! Only the **final** text is ever inserted. Streaming partials get revised as
//! more context arrives, and a keystroke sent to another application cannot be
//! taken back — so partials are display-only.

use std::sync::{Arc, Mutex};

use parakeet_rs::{Nemotron, NemotronMode};
use serde::Serialize;
use tauri::{AppHandle, State};

use crate::insertion::{self, Capabilities, InsertError, InsertMethod};
use crate::transcribe::{is_installed, model_dir, spec, Arch};

/// A dictation session in progress.
struct Session {
    model: Box<Nemotron>,
    /// Everything decoded so far this utterance.
    text: String,
}

#[derive(Default, Clone)]
pub struct DictationState(Arc<Mutex<Option<Session>>>);

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "event")]
pub enum DictationEvent {
    /// Text decoded so far. Superseded by the next partial.
    Partial { text: String },
    Final { text: String },
    Error { message: String },
}

/// Begin a dictation session with the given model.
///
/// Loading is deliberately part of start rather than lazy on first audio: it
/// takes ~3 s for a Nemotron checkpoint, and paying that while the user is
/// already speaking would drop the beginning of the utterance.
#[tauri::command]
pub async fn dictation_start(
    app: AppHandle,
    state: State<'_, DictationState>,
    model_id: String,
    language: String,
) -> Result<(), String> {
    let m = spec(&model_id)?;
    if m.arch != Arch::Nemotron {
        return Err(format!(
            "{} cannot stream. Choose a Nemotron model for dictation.",
            m.label
        ));
    }
    if !is_installed(&app, m) {
        return Err(format!("Model '{}' is not downloaded yet.", m.label));
    }
    let dir = model_dir(&app, &model_id)?;

    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut model = Nemotron::from_pretrained(&dir, None).map_err(|e| e.to_string())?;
        if model.mode() == NemotronMode::Multilingual {
            model.set_target_lang(&language).map_err(|e| e.to_string())?;
        }
        model.reset();
        // Open the input connection now rather than at insertion time: the
        // Wayland portal handshake takes seconds, and doing it here hides that
        // behind the user speaking. Failure is not fatal — they may only want
        // the transcript — so it is reported at insertion instead.
        let _ = crate::insertion::paste::warm_up();

        let mut slot = state.0.lock().map_err(|_| "dictation state poisoned")?;
        *slot = Some(Session {
            model: Box::new(model),
            text: String::new(),
        });
        Ok::<_, String>(())
    })
    .await
    .map_err(|e| format!("could not start dictation: {e}"))?
}

/// Feed a chunk of 16 kHz mono `f32` PCM and get the text so far.
///
/// Raw request body for the same reason the batch path uses one: this is called
/// several times a second and JSON-encoding floats would dominate the cost.
#[tauri::command]
pub async fn dictation_push(
    request: tauri::ipc::Request<'_>,
    state: State<'_, DictationState>,
) -> Result<String, String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("Audio must be sent as a raw request body.".into());
    };
    if bytes.len() % 4 != 0 {
        return Err("Audio buffer is not a whole number of f32 samples.".into());
    }
    let samples: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();

    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut slot = state.0.lock().map_err(|_| "dictation state poisoned")?;
        let session = slot
            .as_mut()
            .ok_or_else(|| "no dictation session is running".to_string())?;

        let emitted = session
            .model
            .transcribe_chunk(&samples)
            .map_err(|e| e.to_string())?;
        session.text.push_str(&emitted);
        Ok::<_, String>(session.text.clone())
    })
    .await
    .map_err(|e| format!("dictation chunk failed: {e}"))?
}

/// End the session and optionally insert the result at the cursor.
///
/// Returns the final text either way, so the caller can display it even when
/// insertion was declined or unavailable.
#[tauri::command]
pub async fn dictation_stop(
    state: State<'_, DictationState>,
    insert: bool,
    method: InsertMethod,
) -> Result<String, String> {
    let state_inner = state.inner().clone();
    let text = tauri::async_runtime::spawn_blocking(move || {
        let mut slot = state_inner
            .0
            .lock()
            .map_err(|_| "dictation state poisoned".to_string())?;
        // Take the session out entirely: the model is hundreds of MB and there
        // is no reason to hold it between utterances here — the batch path has
        // its own cache.
        let session = slot
            .take()
            .ok_or_else(|| "no dictation session is running".to_string())?;
        Ok::<_, String>(session.text)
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
    Ok(text)
}

/// Discard a session without transcribing or inserting.
#[tauri::command]
pub fn dictation_cancel(state: State<'_, DictationState>) {
    if let Ok(mut slot) = state.0.lock() {
        *slot = None;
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
