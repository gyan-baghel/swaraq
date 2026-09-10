use super::*;
use tauri::Manager;
pub fn update(app: &AppHandle, state: &DictationState, id: &str, terminal: bool) {
    let app = app.clone();
    let state = state.clone();
    let id = id.to_string();
    tauri::async_runtime::spawn(async move {
        if terminal {
            tokio::time::sleep(std::time::Duration::from_millis(900)).await;
        }
        let handle = app.clone();
        let _ = app.run_on_main_thread(move || {
            let Ok(inner) = state.inner.lock() else {
                return;
            };
            if inner.snapshot.session_id.as_deref() != Some(&id) {
                return;
            }
            let Some(hud) = handle.get_webview_window("hud") else {
                return;
            };
            let result = (|| -> tauri::Result<()> {
                if inner.snapshot.phase.terminal() || !inner.show_hud {
                    return hud.hide();
                }
                let _ = hud.set_ignore_cursor_events(true);
                let positioning = (|| -> tauri::Result<()> {
                    if let Some(monitor) = hud.current_monitor()?.or(hud.primary_monitor()?) {
                        let size = hud.outer_size()?;
                        let area = monitor.size();
                        let origin = monitor.position();
                        hud.set_position(tauri::PhysicalPosition::new(
                            origin.x + (area.width as i32 - size.width as i32) / 2,
                            origin.y + area.height as i32 - size.height as i32 - 96,
                        ))?;
                    }
                    Ok(())
                })();
                if let Err(error) = positioning {
                    eprintln!("swaraq: HUD positioning unavailable: {error}");
                }
                hud.show()
            })();
            if let Err(error) = result {
                eprintln!("swaraq: HUD window update failed: {error}");
            }
        });
    });
}
