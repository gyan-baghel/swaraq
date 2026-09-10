//! Single process owner for preferences and transcript files. No webview is needed.
use serde::Serialize;
use serde_json::{json, Value};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tauri::{Emitter, Manager};

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageError {
    pub operation: String,
    pub code: String,
    pub message: String,
    pub retryable: bool,
}
impl StorageError {
    pub fn new(operation: &str, code: &str, message: impl ToString) -> Self {
        Self {
            operation: operation.into(),
            code: code.into(),
            message: message.to_string(),
            retryable: code != "invalid_data" && code != "unsupported_version",
        }
    }
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub value: Value,
    pub revision: u64,
    pub ready: bool,
    pub persistence: String,
    pub error: Option<StorageError>,
    pub warnings: Vec<String>,
    pub applied_hold_key: Option<String>,
    pub application_error: Option<StorageError>,
}
pub struct Store {
    pub snapshot: Snapshot,
    pub path: PathBuf,
    pub key: &'static str,
    pub root: Value,
    pub original: Option<Vec<u8>>,
    pub purge_backup: bool,
}
impl Store {
    pub fn new(path: PathBuf, key: &'static str, value: Value) -> Self {
        Self {
            snapshot: Snapshot {
                value,
                revision: 0,
                ready: false,
                persistence: "loading".into(),
                error: None,
                warnings: vec![],
                applied_hold_key: None,
                application_error: None,
            },
            path,
            key,
            root: json!({}),
            original: None,
            purge_backup: false,
        }
    }
    pub fn load(&mut self) -> Result<Value, StorageError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => Some(bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(StorageError::new("load", "read_failed", e)),
        };
        let root = match &bytes {
            Some(bytes) => serde_json::from_slice::<Value>(bytes)
                .map_err(|e| StorageError::new("load", "invalid_data", e))?,
            None => json!({}),
        };
        if !root.is_object() {
            return Err(StorageError::new(
                "load",
                "invalid_data",
                "Storage root must be an object",
            ));
        }
        if let Some(version) = root.get("schemaVersion") {
            if version.as_u64() != Some(1) {
                return Err(StorageError::new(
                    "load",
                    "unsupported_version",
                    "Unsupported storage version; file left unchanged",
                ));
            }
        }
        if bytes.is_some() && root.get(self.key).is_none() {
            return Err(StorageError::new(
                "load",
                "invalid_data",
                "Storage data is missing",
            ));
        }
        self.original = if root.get("schemaVersion").is_none() {
            bytes
        } else {
            None
        };
        self.purge_backup = root["backupCleanupPending"] == true;
        self.root = root;
        Ok(self
            .root
            .get(self.key)
            .cloned()
            .unwrap_or_else(|| self.snapshot.value.clone()))
    }
    pub fn preserve_original(&mut self) -> Result<(), StorageError> {
        if self.original.is_none() && !self.snapshot.warnings.is_empty() {
            self.original = Some(
                fs::read(&self.path).map_err(|e| StorageError::new("backup", "read_failed", e))?,
            );
        }
        Ok(())
    }
    pub fn fail(&mut self, error: StorageError) {
        self.snapshot.error = Some(error);
        self.snapshot.persistence = if self.snapshot.ready {
            "unsaved"
        } else {
            "error"
        }
        .into();
        self.snapshot.revision += 1;
    }
    pub fn require_ready(&self) -> Result<(), StorageError> {
        if self.snapshot.ready {
            Ok(())
        } else {
            Err(StorageError::new(
                "mutate",
                "not_ready",
                "Storage is not loaded; retry loading first",
            ))
        }
    }
    pub fn save(&mut self) {
        let measurement = crate::diagnostics::Measurement::start(if self.key == "settings" {
            "storage.settings"
        } else {
            "storage.history"
        });
        self.snapshot.revision += 1;
        if self.purge_backup {
            self.root["backupCleanupPending"] = json!(true);
        }
        self.root[self.key] = self.snapshot.value.clone();
        self.root["schemaVersion"] = json!(1);
        let result = (|| -> std::io::Result<()> {
            fs::create_dir_all(self.path.parent().expect("store directory"))?;
            let backup = self.path.with_extension("json.pre-migration");
            if let Some(bytes) = &self.original {
                // Never replace a previous backup, or silently accept different original bytes.
                if backup.exists() {
                    if fs::read(&backup)? != *bytes {
                        return Err(std::io::Error::other(
                            "Migration backup already exists with different data",
                        ));
                    }
                } else {
                    atomic_write(&backup, bytes)?;
                }
            }
            atomic_write(&self.path, &serde_json::to_vec_pretty(&self.root)?)?;
            self.original = None;
            if self.purge_backup {
                match fs::remove_file(&backup) {
                    Ok(()) => (),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                    Err(e) => return Err(e),
                }
                self.root
                    .as_object_mut()
                    .unwrap()
                    .remove("backupCleanupPending");
                atomic_write(&self.path, &serde_json::to_vec_pretty(&self.root)?)?;
                self.purge_backup = false;
            }
            Ok(())
        })();
        match result {
            Ok(()) => {
                measurement.finish();
                self.snapshot.persistence = "saved".into();
                self.snapshot.error = None;
            }
            Err(e) => self.fail(StorageError::new("save", "write_failed", e)),
        }
    }
}
fn atomic_write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    let result = (|| {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&tmp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&tmp, path)?;
        #[cfg(unix)]
        fs::File::open(path.parent().expect("parent"))?.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
pub struct Data {
    pub settings: Store,
    pub history: Store,
    pub privacy_generation: u64,
    pub deleted_sessions: std::collections::HashSet<String>,
}
#[derive(Clone)]
pub struct Storage(pub Arc<Mutex<Data>>, Arc<tokio::sync::Mutex<()>>);
impl Storage {
    pub fn new(directory: PathBuf) -> Self {
        Self(
            Arc::new(Mutex::new(Data {
                privacy_generation: 0,
                deleted_sessions: Default::default(),
                settings: Store::new(
                    directory.join("settings.json"),
                    "settings",
                    crate::settings::defaults(),
                ),
                history: Store::new(directory.join("history.json"), "entries", json!([])),
            })),
            Arc::new(tokio::sync::Mutex::new(())),
        )
    }
}
// Disk I/O and mutations run on the blocking pool, serialized by this owner.
// Events are emitted after releasing the lock; consumers filter revisions.
pub async fn run<R: Send + 'static>(
    app: tauri::AppHandle,
    operation: impl FnOnce(&mut Data) -> Result<R, StorageError> + Send + 'static,
) -> Result<R, StorageError> {
    let storage = app.state::<Storage>().inner().clone();
    let _queue = storage.1.clone().lock_owned().await;
    let (result, settings, history) = tauri::async_runtime::spawn_blocking(move || {
        let mut data = storage
            .0
            .lock()
            .map_err(|_| StorageError::new("storage", "lock_failed", "Storage lock unavailable"))?;
        let revisions = (
            data.settings.snapshot.revision,
            data.history.snapshot.revision,
        );
        let result = operation(&mut data);
        Ok::<_, StorageError>((
            result,
            (data.settings.snapshot.revision != revisions.0)
                .then(|| data.settings.snapshot.clone()),
            (data.history.snapshot.revision != revisions.1).then(|| data.history.snapshot.clone()),
        ))
    })
    .await
    .map_err(|e| StorageError::new("storage", "worker_failed", e))??;
    if let Some(settings) = settings {
        let _ = app.emit("settings-changed", settings);
    }
    if let Some(history) = history {
        crate::dictation::history_changed(&app, &history);
        let _ = app.emit("history-changed", history);
    }
    result
}
pub fn initialize(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let _ = run(app.clone(), |data| {
            crate::settings::load(&mut data.settings);
            crate::history::load(data);
            Ok(data.settings.snapshot.clone())
        })
        .await;
        loop {
            // This background worker is independent of all webview lifetimes.
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            let _ = run(app.clone(), |data| {
                crate::history::prune(data, chrono::Utc::now());
                Ok(data.history.snapshot.clone())
            })
            .await;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Directory(PathBuf);
    impl Directory {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "swaraq-storage-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
        fn data(&self) -> Data {
            Arc::try_unwrap(storage_owner(self.0.clone()).0)
                .ok()
                .unwrap()
                .into_inner()
                .unwrap()
        }
    }
    fn storage_owner(path: PathBuf) -> Storage {
        let owner = Storage::new(path);
        {
            let mut data = owner.0.lock().unwrap();
            crate::settings::load(&mut data.settings);
            crate::history::load(&mut data);
        }
        owner
    }
    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn entry(id: &str) -> Value {
        json!({"id":id,"text":"hello","createdAt":chrono::Utc::now().to_rfc3339(),"modelId":"nemotron-en-int8","language":"auto"})
    }

    #[test]
    fn defaults_initialize_without_webview_and_survive_restart() {
        let dir = Directory::new();
        let mut data = dir.data();
        assert!(data.settings.snapshot.ready && data.history.snapshot.ready);
        data.settings.snapshot.value["historyEnabled"] = json!(true);
        data.settings.save();
        crate::history::upsert(&mut data, &mut entry("session")).unwrap();
        let next = dir.data();
        assert_eq!(next.history.snapshot.value[0]["id"], "session");
        assert_eq!(next.settings.snapshot.value["historyEnabled"], true);
    }
    #[test]
    fn migration_preserves_unknown_fields_and_original_bytes() {
        let dir = Directory::new();
        let path = dir.0.join("settings.json");
        let bytes = br#"{"extension":9,"settings":{"language":"en-US","futureFlag":true,"historyRetentionDays":8}}"#;
        fs::write(&path, bytes).unwrap();
        let data = dir.data();
        assert_eq!(data.settings.snapshot.value["futureFlag"], true);
        assert_eq!(data.settings.snapshot.value["historyRetentionDays"], 30);
        assert_eq!(data.settings.root["extension"], 9);
        assert_eq!(
            fs::read(path.with_extension("json.pre-migration")).unwrap(),
            bytes
        );
        assert!(!data.settings.snapshot.warnings.is_empty());
    }
    #[test]
    fn corrupt_and_future_files_are_not_overwritten() {
        for bytes in [
            "broken",
            "[]",
            r#"{"schemaVersion":2,"settings":{}}"#,
            r#"{"schemaVersion":1}"#,
        ] {
            let dir = Directory::new();
            let path = dir.0.join("settings.json");
            fs::write(&path, bytes).unwrap();
            let data = dir.data();
            assert!(!data.settings.snapshot.ready);
            assert!(data.settings.require_ready().is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), bytes);
        }
    }
    #[test]
    fn write_failure_retains_memory_and_retry_saves_latest() {
        let dir = Directory::new();
        let mut data = dir.data();
        let original = fs::read(&data.settings.path).unwrap();
        fs::create_dir(data.settings.path.with_extension("tmp")).unwrap();
        data.settings.snapshot.value["language"] = json!("fr");
        data.settings.save();
        assert_eq!(data.settings.snapshot.persistence, "unsaved");
        assert_eq!(fs::read(&data.settings.path).unwrap(), original);
        data.settings.snapshot.value["language"] = json!("de");
        fs::remove_dir(data.settings.path.with_extension("tmp")).unwrap();
        data.settings.save();
        assert_eq!(dir.data().settings.snapshot.value["language"], "de");
    }
    #[test]
    fn failed_backup_never_replaces_original() {
        let dir = Directory::new();
        let path = dir.0.join("settings.json");
        let bytes = r#"{"settings":{"language":"fr"}}"#;
        fs::write(&path, bytes).unwrap();
        fs::create_dir(path.with_extension("json.pre-migration")).unwrap();
        let data = dir.data();
        assert_eq!(data.settings.snapshot.persistence, "unsaved");
        assert_eq!(fs::read_to_string(path).unwrap(), bytes);
    }
    #[test]
    fn failed_add_then_clear_does_not_resurrect_transcript() {
        let dir = Directory::new();
        let mut data = dir.data();
        data.settings.snapshot.value["historyEnabled"] = json!(true);
        fs::create_dir(data.history.path.with_extension("tmp")).unwrap();
        crate::history::upsert(&mut data, &mut entry("a")).unwrap();
        assert_eq!(data.history.snapshot.persistence, "unsaved");
        crate::history::delete(&mut data, None).unwrap();
        fs::remove_dir(data.history.path.with_extension("tmp")).unwrap();
        data.history.save();
        assert_eq!(dir.data().history.snapshot.value, json!([]));
    }
    #[test]
    fn history_deduplicates_preserves_creation_time_and_checks_enablement() {
        let dir = Directory::new();
        let mut data = dir.data();
        crate::history::upsert(&mut data, &mut entry("a")).unwrap();
        assert_eq!(data.history.snapshot.value, json!([]));
        data.settings.snapshot.value["historyEnabled"] = json!(true);
        let mut first = entry("a");
        first["outcome"] = json!("insertion-failed");
        crate::history::upsert(&mut data, &mut first).unwrap();
        let mut second = entry("a");
        second["text"] = json!("recovered");
        crate::history::upsert(&mut data, &mut second).unwrap();
        assert_eq!(data.history.snapshot.value.as_array().unwrap().len(), 1);
        assert_eq!(
            data.history.snapshot.value[0]["createdAt"],
            first["createdAt"]
        );
        assert_eq!(
            data.history.snapshot.value[0]["outcome"],
            "insertion-failed"
        );
    }
    #[test]
    fn retention_waits_for_settings_and_removes_obsolete_backup() {
        let dir = Directory::new();
        let mut data = dir.data();
        let now = chrono::Utc::now();
        let mut old = entry("old");
        old["createdAt"] = json!((now - chrono::Duration::days(31)).to_rfc3339());
        let mut edge = entry("edge");
        edge["createdAt"] = json!((now - chrono::Duration::days(30)).to_rfc3339());
        data.history.snapshot.value = json!([old, edge]);
        data.settings.snapshot.ready = false;
        crate::history::prune(&mut data, now);
        assert_eq!(data.history.snapshot.value.as_array().unwrap().len(), 2);
        let backup = data.history.path.with_extension("json.pre-migration");
        fs::write(&backup, b"private").unwrap();
        data.settings.snapshot.ready = true;
        crate::history::prune(&mut data, now);
        assert_eq!(data.history.snapshot.value.as_array().unwrap().len(), 1);
        assert!(!backup.exists());
    }
    #[test]
    fn malformed_history_is_quarantined_before_repair() {
        let dir = Directory::new();
        let path = dir.0.join("history.json");
        fs::write(&path, r#"{"schemaVersion":1,"entries":[{"text":"bad"}]}"#).unwrap();
        let data = dir.data();
        assert!(data.history.snapshot.ready);
        assert_eq!(data.history.snapshot.value, json!([]));
        assert!(path.with_extension("json.pre-migration").exists());
    }
    #[test]
    fn appearance_import_cannot_overwrite_user_choice_or_repeat_after_restart() {
        let dir = Directory::new();
        let mut data = dir.data();
        crate::settings::import_appearance(&mut data.settings, "dark".into()).unwrap();
        crate::settings::import_appearance(&mut data.settings, "light".into()).unwrap();
        assert_eq!(data.settings.snapshot.value["appearance"], "dark");
        let mut next = dir.data();
        crate::settings::import_appearance(&mut next.settings, "light".into()).unwrap();
        assert_eq!(next.settings.snapshot.value["appearance"], "dark");
        crate::settings::update(&mut next, crate::settings::defaults()).unwrap();
        crate::settings::import_appearance(&mut next.settings, "dark".into()).unwrap();
        assert_eq!(next.settings.snapshot.value["appearance"], "system");
    }
    #[test]
    fn explicit_appearance_before_import_wins() {
        let dir = Directory::new();
        let mut data = dir.data();
        crate::settings::update(&mut data, json!({"appearance":"light"})).unwrap();
        crate::settings::import_appearance(&mut data.settings, "dark".into()).unwrap();
        assert_eq!(data.settings.snapshot.value["appearance"], "light");
    }
    #[test]
    fn patches_merge_and_invalid_patch_leaves_state_untouched() {
        let dir = Directory::new();
        let mut data = dir.data();
        crate::settings::update(&mut data, json!({"language":"fr"})).unwrap();
        crate::settings::update(&mut data, json!({"showHud":false})).unwrap();
        assert_eq!(data.settings.snapshot.value["language"], "fr");
        assert_eq!(data.settings.snapshot.value["showHud"], false);
        let before = data.settings.snapshot.value.clone();
        assert!(crate::settings::update(&mut data, json!({"historyRetentionDays":0})).is_err());
        assert_eq!(data.settings.snapshot.value, before);
    }
    #[test]
    fn failed_native_application_keeps_last_applied_key() {
        let dir = Directory::new();
        let mut data = dir.data();
        let previous = data.settings.snapshot.applied_hold_key.clone();
        // Inject invalid native input after validation to exercise application failure.
        data.settings.snapshot.value["holdKey"] = json!("unsupported");
        crate::settings::apply(&mut data.settings);
        assert_eq!(data.settings.snapshot.applied_hold_key, previous);
        assert!(data.settings.snapshot.application_error.is_some());
    }
    #[test]
    fn backup_cleanup_failure_is_recovered_after_restart() {
        let dir = Directory::new();
        let mut data = dir.data();
        let backup = data.history.path.with_extension("json.pre-migration");
        fs::create_dir(&backup).unwrap();
        crate::history::delete(&mut data, None).unwrap();
        assert_eq!(data.history.snapshot.persistence, "unsaved");
        let disk: Value = serde_json::from_slice(&fs::read(&data.history.path).unwrap()).unwrap();
        assert_eq!(disk["backupCleanupPending"], true);
        let mut next = dir.data();
        assert_eq!(next.history.snapshot.persistence, "unsaved");
        fs::remove_dir(backup).unwrap();
        next.history.save();
        assert_eq!(next.history.snapshot.persistence, "saved");
        assert!(next.history.root.get("backupCleanupPending").is_none());
    }
    #[test]
    fn outcome_update_never_recreates_deleted_entries() {
        let dir = Directory::new();
        let mut data = dir.data();
        data.settings.snapshot.value["historyEnabled"] = json!(true);
        crate::history::upsert(&mut data, &mut entry("a")).unwrap();
        crate::history::update_outcome(&mut data, "a".into(), json!("insertion-failed")).unwrap();
        assert_eq!(
            data.history.snapshot.value[0]["outcome"],
            "insertion-failed"
        );
        crate::history::delete(&mut data, Some("a".into())).unwrap();
        crate::history::update_outcome(&mut data, "a".into(), json!("inserted")).unwrap();
        assert_eq!(data.history.snapshot.value, json!([]));
    }
    #[test]
    fn history_load_can_retry_after_file_is_repaired() {
        let dir = Directory::new();
        let path = dir.0.join("history.json");
        fs::write(&path, "corrupt").unwrap();
        let mut data = dir.data();
        assert!(!data.history.snapshot.ready);
        assert!(data.settings.snapshot.ready);
        fs::write(&path, r#"{"entries":[]}"#).unwrap();
        crate::history::load(&mut data);
        assert!(data.history.snapshot.ready);
        assert!(data.history.snapshot.error.is_none());
    }
    #[test]
    fn concurrent_settings_patches_preserve_unrelated_fields() {
        let dir = Directory::new();
        let data = Arc::new(Mutex::new(dir.data()));
        let workers: Vec<_> = [json!({"language":"fr"}), json!({"showHud":false})]
            .into_iter()
            .map(|patch| {
                let data = data.clone();
                std::thread::spawn(move || {
                    crate::settings::update(&mut data.lock().unwrap(), patch).unwrap()
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap();
        }
        let data = data.lock().unwrap();
        assert_eq!(data.settings.snapshot.value["language"], "fr");
        assert_eq!(data.settings.snapshot.value["showHud"], false);
        let restarted = dir.data();
        assert_eq!(
            restarted.settings.snapshot.value,
            data.settings.snapshot.value
        );
    }
    #[test]
    fn forever_retention_and_empty_results_do_not_change_history() {
        let dir = Directory::new();
        let mut data = dir.data();
        data.settings.snapshot.value["historyEnabled"] = json!(true);
        data.settings.snapshot.value["historyRetentionDays"] = Value::Null;
        let mut old = entry("old");
        old["createdAt"] = json!("2000-01-01T00:00:00Z");
        crate::history::upsert(&mut data, &mut old).unwrap();
        let revision = data.history.snapshot.revision;
        let mut empty = entry("empty");
        empty["text"] = json!("  ");
        crate::history::upsert(&mut data, &mut empty).unwrap();
        crate::history::prune(&mut data, chrono::Utc::now());
        assert_eq!(data.history.snapshot.revision, revision);
        assert_eq!(data.history.snapshot.value.as_array().unwrap().len(), 1);
    }
    #[test]
    fn disabling_then_reenabling_history_invalidates_active_session_writes() {
        let dir = Directory::new();
        let mut data = dir.data();
        crate::settings::update(&mut data, json!({"historyEnabled":true})).unwrap();
        let token = data.privacy_generation;
        crate::settings::update(&mut data, json!({"historyEnabled":false})).unwrap();
        crate::settings::update(&mut data, json!({"historyEnabled":true})).unwrap();
        crate::history::session_upsert(&mut data, token, &mut entry("late")).unwrap();
        assert_eq!(data.history.snapshot.value, json!([]));
    }
    #[test]
    fn clearing_or_deleting_history_cannot_be_undone_by_late_session_completion() {
        let dir = Directory::new();
        let mut data = dir.data();
        data.settings.snapshot.value["historyEnabled"] = json!(true);
        let token = data.privacy_generation;
        crate::history::session_upsert(&mut data, token, &mut entry("a")).unwrap();
        crate::history::delete(&mut data, Some("a".into())).unwrap();
        crate::history::session_upsert(&mut data, token, &mut entry("a")).unwrap();
        assert_eq!(data.history.snapshot.value, json!([]));
        crate::history::session_upsert(&mut data, token, &mut entry("b")).unwrap();
        crate::history::delete(&mut data, None).unwrap();
        crate::history::session_upsert(&mut data, token, &mut entry("c")).unwrap();
        assert_eq!(data.history.snapshot.value, json!([]));
    }
}
