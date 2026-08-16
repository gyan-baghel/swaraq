pub mod audio;
mod dictation;
pub mod hotkey;
pub mod insertion;
mod transcribe;
mod tray;

use dictation::DictationState;
use tauri::{Emitter, Manager};
use transcribe::ModelCache;
use tray::{CloseAction, TrayAvailable};

/// Watch the keyboard for the hold key and drive dictation from it.
///
/// Press and release are separate events rather than a toggle, which is the
/// whole point: the utterance ends when the user lets go, not when a silence
/// timer guesses that they finished.
#[cfg(target_os = "linux")]
fn start_hold_to_talk(app: tauri::AppHandle) {
    hotkey::listen(move |event| {
        let name = match event {
            hotkey::HotkeyEvent::Pressed => "dictation-press",
            hotkey::HotkeyEvent::Released => "dictation-release",
        };
        let _ = app.emit(name, ());
    });
}

/// Windows and macOS have no equivalent yet: `tauri-plugin-global-shortcut`
/// reports presses but not releases, so hold-to-talk there needs a native hook.
#[cfg(not(target_os = "linux"))]
fn start_hold_to_talk(_app: tauri::AppHandle) {}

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
        // Keeps a second copy from starting; the running instance surfaces.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            // The window may be hidden in the tray, and a hidden window cannot
            // take focus — so show it first. Without this, relaunching looks
            // like nothing happened.
            tray::show_main(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        // Launch at login is opt-in from Settings; registering the plugin does
        // not enable it.
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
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

            // Must come before the close handler can fire: it decides whether
            // closing the window hides the app or quits it.
            let tray_available = tray::install(app.handle());
            app.manage(TrayAvailable(tray_available));

            start_hold_to_talk(app.handle().clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            // Only the main window. The HUD closing must never quit the app.
            if window.label() != "main" {
                return;
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let app = window.app_handle();
                let available = app
                    .try_state::<TrayAvailable>()
                    .map(|t| t.0)
                    .unwrap_or(false);

                match tray::close_action(available) {
                    CloseAction::Hide => {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                    CloseAction::Quit => {
                        // Exit explicitly rather than letting the close through:
                        // the hidden HUD window keeps Tauri's window map
                        // non-empty, so ExitRequested would never fire and the
                        // process would linger invisibly.
                        tray::shutdown(app);
                        app.exit(0);
                    }
                }
            }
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
            dictation::input_access_status,
            dictation::grant_input_access,
            dictation::input_access_script,
            dictation::autostart_enabled,
            dictation::set_autostart,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
