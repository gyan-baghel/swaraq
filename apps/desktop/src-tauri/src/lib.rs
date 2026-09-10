pub mod audio;
mod dictation;
mod diagnostics;
mod history;
pub mod hotkey;
pub mod insertion;
mod session;
mod settings;
mod storage;
mod transcribe;
mod tray;

use dictation::DictationState;
use tauri::Manager;
use transcribe::ModelCache;
use tray::{CloseAction, TrayAvailable};

/// Watch the keyboard for the hold key and drive dictation from it.
///
/// Press and release are separate events rather than a toggle, which is the
/// whole point: the utterance ends when the user lets go, not when a silence
/// timer guesses that they finished.
#[cfg(target_os = "linux")]
fn start_hold_to_talk(app: tauri::AppHandle) {
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    hotkey::listen(move |event| { let _ = tx.send(matches!(event, hotkey::HotkeyEvent::Pressed)); });
    tauri::async_runtime::spawn(async move {
        while let Some(pressed) = rx.recv().await { dictation::shortcut(app.clone(), pressed).await; }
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

/// Make the HUD float above other windows without ever taking focus.
///
/// The panel appears while the user is typing into someone else's window, so it
/// must never become the focus target — otherwise the dictated text lands in
/// the panel instead of at their cursor, and their typing is interrupted.
///
/// Tauri's `focusable: false` is **not sufficient on its own**. It maps to
/// `tao`'s `set_accept_focus` (see tao-0.35.3 linux/window.rs:579) and nothing
/// else, and GTK has two separate properties here:
///
/// - `accept_focus`  — decline focus the window manager tries to *give* us
/// - `focus_on_map`  — do not *ask* for focus when the window is shown
///
/// Only the first was being set, so every `show()` still requested focus at map
/// time. This sets both, plus a utility type hint so window managers treat it
/// as an accessory rather than a document window.
///
/// The equivalents elsewhere are an `NSPanel` with
/// `NSWindowStyleMaskNonactivatingPanel` on macOS and `WS_EX_NOACTIVATE` on
/// Windows; neither is wired up here.
#[cfg(target_os = "linux")]
fn make_non_activating(hud: &tauri::WebviewWindow) {
    use gtk::prelude::GtkWindowExt;

    let _ = hud.set_focusable(false);
    match hud.gtk_window() {
        Ok(window) => {
            if crate::diagnostics::enabled() {
                use gtk::prelude::{ObjectExt, WidgetExt};
                eprintln!("swaraq-diagnostics backend={}", window.display().type_().name());
            }
            window.set_accept_focus(false);
            window.set_focus_on_map(false);
            window.set_type_hint(gtk::gdk::WindowTypeHint::Utility);
        }
        Err(e) => {
            eprintln!("swaraq: could not reach the HUD's GTK window ({e}); it may steal focus")
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn make_non_activating(hud: &tauri::WebviewWindow) {
    // macOS needs an NSPanel and Windows WS_EX_NOACTIVATE; neither is
    // implemented, so the HUD may take focus on those platforms.
    let _ = hud.set_focusable(false);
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
            if let Some(hud) = app.get_webview_window("hud") {
                make_non_activating(&hud);
            }

            // Must come before the close handler can fire: it decides whether
            // closing the window hides the app or quits it.
            let tray_available = tray::install(app.handle());
            app.manage(TrayAvailable(tray_available));

            app.manage(storage::Storage::new(app.path().app_data_dir()?));
            storage::initialize(app.handle().clone());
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
                        api.prevent_close();
                        tray::quit(app);
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            transcribe::list_models,
            settings::settings_snapshot,
            settings::settings_update,
            settings::settings_reset,
            settings::settings_retry,
            settings::settings_import_appearance,
            history::history_snapshot,
            history::history_upsert,
            history::history_update_outcome,
            history::history_delete,
            history::history_retry,
            transcribe::model_languages,
            transcribe::download_model,
            transcribe::delete_model,
            transcribe::unload_model,
            transcribe::transcribe,
            dictation::dictation_start,
            dictation::dictation_snapshot,
            dictation::dictation_copy,
            dictation::dictation_retry_insertion,
            dictation::dictation_live_capability,
            dictation::audio_devices,
            dictation::microphone_test_start,
            dictation::microphone_test_stop,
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
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(|app, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                if !tray::exit_ready() { api.prevent_exit(); tray::quit(app); }
            }
        });
}
