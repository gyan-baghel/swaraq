pub mod audio;
mod dictation;
pub mod insertion;
mod transcribe;

use dictation::DictationState;
use tauri::{Emitter, Manager};
use transcribe::ModelCache;

/// Argument the GNOME custom keybinding (and the Windows/macOS global
/// shortcut) uses to toggle dictation in the already-running instance.
const TOGGLE_FLAG: &str = "--toggle-dictation";

/// Tell the frontend to start or stop dictating. Sent from whichever mechanism
/// caught the hotkey.
fn emit_toggle(app: &tauri::AppHandle) {
    let _ = app.emit("dictation-toggle", ());
}

/// Let the webview reach the microphone.
///
/// WebKitGTK denies `getUserMedia` outright unless the embedder answers the
/// `permission-request` signal — the page just gets a `NotAllowedError`, with
/// no prompt shown and nothing in the OS settings to change. The media-stream
/// setting is off by default too, so both have to be turned on.
///
/// Only `UserMediaPermissionRequest` is granted. Blanket-allowing every
/// permission class would also hand out geolocation and notifications, which
/// this app has no business asking for.
#[cfg(target_os = "linux")]
fn allow_microphone(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use webkit2gtk::glib::ObjectExt;
    use webkit2gtk::{PermissionRequestExt, SettingsExt, UserMediaPermissionRequest, WebViewExt};

    window.with_webview(|webview| {
        let view = webview.inner();
        if let Some(settings) = WebViewExt::settings(&view) {
            settings.set_enable_media_stream(true);
            settings.set_enable_mediasource(true);
        }
        view.connect_permission_request(|_, request| {
            if request.is::<UserMediaPermissionRequest>() {
                request.allow();
                true
            } else {
                // Not ours to grant — let WebKit apply its default.
                false
            }
        });
    })
}

#[cfg(not(target_os = "linux"))]
fn allow_microphone(_window: &tauri::WebviewWindow) -> tauri::Result<()> {
    // macOS uses the NSMicrophoneUsageDescription in Info.plist; Windows uses
    // the system privacy settings. Neither needs a webview-level grant.
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Must be registered first so a second launch is routed here rather
        // than starting another copy of the app. This is what makes the GNOME
        // custom keybinding work as a hotkey on Wayland.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            if argv.iter().any(|a| a == TOGGLE_FLAG) {
                emit_toggle(app);
            } else if let Some(window) = app.get_webview_window("main") {
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .manage(ModelCache::default())
        .manage(DictationState::default())
        .setup(|app| {
            if let Some(window) = app.get_webview_window("main") {
                allow_microphone(&window)?;
            }
            // The HUD appears while the user is typing into someone else's
            // window. If it can take focus, showing it steals focus from that
            // window and the synthetic paste lands in the HUD instead of where
            // the cursor was. `focus: false` only covers creation, so the
            // window must be made permanently unfocusable.
            if let Some(hud) = app.get_webview_window("hud") {
                let _ = hud.set_focusable(false);
            }

            // Open the synthetic-input connection now, at launch.
            //
            // On Wayland this performs the RemoteDesktop portal handshake,
            // which raises a permission dialog and takes seconds. Doing it
            // lazily meant the dialog appeared mid-dictation and stole focus
            // from the window the user was dictating into, so the text only
            // landed once they dismissed it. At startup the prompt is
            // expected, and by the time anyone speaks the connection is live.
            //
            // Off-thread: a portal that is slow to answer must not delay the
            // window appearing. Failure is not fatal — the transcript is still
            // useful — so it is reported later, at insertion time.
            std::thread::spawn(|| {
                if let Err(e) = insertion::paste::warm_up() {
                    eprintln!("whisper: input connection unavailable at startup: {e}");
                }
            });
            // A launch that only carries the toggle flag has already been
            // handled by single-instance in the running process; when we *are*
            // the first instance there is nothing to toggle yet.
            if std::env::args().any(|a| a == TOGGLE_FLAG) {
                emit_toggle(app.handle());
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            transcribe::list_models,
            transcribe::model_languages,
            transcribe::download_model,
            transcribe::unload_model,
            transcribe::transcribe,
            dictation::dictation_start,
            dictation::audio_devices,
            dictation::dictation_stop,
            dictation::dictation_cancel,
            dictation::insertion_capabilities,
            dictation::insert_text,
            dictation::selected_text,
            dictation::replace_selection,
            dictation::install_global_shortcut,
            dictation::remove_global_shortcut,
            dictation::global_shortcut_status,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
