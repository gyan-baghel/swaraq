use super::*;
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
    let mut inner = state
        .inner
        .lock()
        .map_err(|_| "Session state unavailable")?;
    if inner.active.is_some() || inner.shutting_down {
        return Err("Stop dictation before testing the microphone".into());
    }
    state.capture.start(
        device,
        Box::new(move |block| {
            let _ = app.emit("microphone-test-level", block.rms);
        }),
    )?;
    inner.microphone_test = true;
    Ok(())
}

#[tauri::command]
pub fn microphone_test_stop(state: State<'_, DictationState>) {
    if let Ok(mut inner) = state.inner.lock() {
        if inner.microphone_test {
            state.capture.stop();
            inner.microphone_test = false;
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
