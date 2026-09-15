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
