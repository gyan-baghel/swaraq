mod transcribe;

use transcribe::ModelCache;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_clipboard_manager::init())
        .manage(ModelCache::default())
        .invoke_handler(tauri::generate_handler![
            transcribe::list_models,
            transcribe::model_languages,
            transcribe::download_model,
            transcribe::unload_model,
            transcribe::transcribe,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
