use crate::storage::{self, Data, Snapshot, StorageError};
use chrono::{DateTime, Utc};
use serde_json::{json, Value};

fn valid_entry(entry: &Value) -> bool {
    ["id", "text", "modelId", "language"]
        .iter()
        .all(|k| entry[k].is_string())
        && entry["id"].as_str().is_some_and(|s| !s.is_empty())
        && entry["createdAt"]
            .as_str()
            .is_some_and(|s| DateTime::parse_from_rfc3339(s).is_ok())
        && valid_outcome(&entry["outcome"])
}
fn valid_outcome(outcome: &Value) -> bool {
    outcome.is_null()
        || matches!(
            outcome.as_str(),
            Some(
                "inserted"
                    | "insertion-failed"
                    | "scratchpad-ready"
                    | "cancelled"
                    | "no-speech"
                    | "failed"
            )
        )
}
pub fn load(data: &mut Data) {
    let store = &mut data.history;
    match store.load().and_then(|v| {
        v.as_array()
            .cloned()
            .ok_or_else(|| StorageError::new("load", "invalid_data", "History must be an array"))
    }) {
        Ok(entries) => {
            let mut ids = std::collections::HashSet::new();
            let count = entries.len();
            let entries: Vec<_> = entries
                .into_iter()
                .filter(|v| valid_entry(v) && ids.insert(v["id"].as_str().unwrap().to_string()))
                .collect();
            store.snapshot.warnings = if count != entries.len() {
                vec!["Skipped invalid or duplicate history records; original retained in migration backup".into()]
            } else {
                vec![]
            };
            if let Err(e) = store.preserve_original() {
                store.fail(e);
                return;
            }
            store.snapshot.value = json!(entries);
            store.snapshot.ready = true;
            store.save();
            prune(data, Utc::now());
        }
        Err(e) => {
            store.snapshot.ready = false;
            store.fail(e);
        }
    }
}
pub fn prune(data: &mut Data, now: DateTime<Utc>) {
    if !data.settings.snapshot.ready || !data.history.snapshot.ready {
        return;
    }
    let Some(days) = data.settings.snapshot.value["historyRetentionDays"].as_i64() else {
        return;
    };
    let cutoff = now - chrono::Duration::days(days);
    let entries = data
        .history
        .snapshot
        .value
        .as_array_mut()
        .expect("validated history");
    let before = entries.len();
    entries.retain(|entry| {
        entry["createdAt"]
            .as_str()
            .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
            .is_some_and(|date| date >= cutoff)
    });
    if before != entries.len() {
        data.history.purge_backup = true;
        data.history.save();
    }
}
#[tauri::command]
pub async fn history_snapshot(app: tauri::AppHandle) -> Result<Snapshot, StorageError> {
    storage::run(app, |data| Ok(data.history.snapshot.clone())).await
}
#[derive(serde::Serialize)]
pub struct UpsertResult {
    #[serde(flatten)]
    snapshot: Snapshot,
    status: &'static str,
}
#[tauri::command]
pub async fn history_upsert(
    app: tauri::AppHandle,
    mut entry: Value,
) -> Result<UpsertResult, StorageError> {
    storage::run(app, move |data| {
        data.settings.require_ready()?;
        let requested = data.settings.snapshot.value["historyEnabled"] == true
            && !entry["text"].as_str().is_some_and(|s| s.trim().is_empty());
        let snapshot = upsert(data, &mut entry)?;
        let status = if !requested {
            "not-requested"
        } else if snapshot.persistence == "saved" {
            "saved"
        } else {
            "failed"
        };
        Ok(UpsertResult { snapshot, status })
    })
    .await
}

pub(crate) fn upsert(data: &mut Data, entry: &mut Value) -> Result<Snapshot, StorageError> {
    data.settings.require_ready()?;
    if data.settings.snapshot.value["historyEnabled"] != true
        || entry["text"].as_str().is_some_and(|s| s.trim().is_empty())
    {
        return Ok(data.history.snapshot.clone());
    }
    data.history.require_ready()?;
    if !valid_entry(entry) {
        return Err(StorageError::new(
            "add",
            "invalid_data",
            "Invalid history record",
        ));
    }
    let entries = data.history.snapshot.value.as_array_mut().unwrap();
    if let Some(old) = entries.iter().find(|old| old["id"] == entry["id"]) {
        entry["createdAt"] = old["createdAt"].clone();
        let mut merged = old.clone();
        for (key, value) in entry.as_object().unwrap() {
            merged[key] = value.clone();
        }
        *entry = merged;
    }
    entries.retain(|old| old["id"] != entry["id"]);
    entries.insert(0, entry.clone());
    prune(data, Utc::now());
    data.history.save();
    Ok(data.history.snapshot.clone())
}
#[tauri::command]
pub async fn history_update_outcome(
    app: tauri::AppHandle,
    id: String,
    outcome: Value,
) -> Result<Snapshot, StorageError> {
    storage::run(app, move |data| update_outcome(data, id, outcome)).await
}
pub(crate) fn update_outcome(
    data: &mut Data,
    id: String,
    outcome: Value,
) -> Result<Snapshot, StorageError> {
    data.history.require_ready()?;
    if !valid_outcome(&outcome) {
        return Err(StorageError::new(
            "update",
            "invalid_data",
            "Invalid insertion outcome",
        ));
    }
    if let Some(entry) = data
        .history
        .snapshot
        .value
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|v| v["id"] == id)
    {
        entry["outcome"] = outcome;
        data.history.save();
    }
    Ok(data.history.snapshot.clone())
}

#[tauri::command]
pub async fn history_delete(
    app: tauri::AppHandle,
    id: Option<String>,
) -> Result<Snapshot, StorageError> {
    storage::run(app, move |data| delete(data, id)).await
}
pub(crate) fn delete(data: &mut Data, id: Option<String>) -> Result<Snapshot, StorageError> {
    data.history.require_ready()?;
    if let Some(id) = &id {
        data.deleted_sessions.insert(id.clone());
    } else {
        data.privacy_generation += 1;
    }
    data.history
        .snapshot
        .value
        .as_array_mut()
        .unwrap()
        .retain(|v| id.as_ref().is_some_and(|id| v["id"] != *id));
    data.history.purge_backup = true;
    data.history.save();
    Ok(data.history.snapshot.clone())
}

#[tauri::command]
pub async fn history_retry(
    app: tauri::AppHandle,
    operation: String,
) -> Result<Snapshot, StorageError> {
    storage::run(app, move |data| {
        match operation.as_str() {
            "load" if !data.history.snapshot.ready => load(data),
            "save" => {
                data.history.require_ready()?;
                data.history.save();
            }
            _ => {
                return Err(StorageError::new(
                    "retry",
                    "invalid_data",
                    "Invalid retry operation",
                ))
            }
        }
        Ok(data.history.snapshot.clone())
    })
    .await
}

/// A session privacy token is captured before recording. Never recreate data
/// cleared/deleted/disabled while that session was active.
pub(crate) fn session_upsert(
    data: &mut Data,
    generation: u64,
    entry: &mut Value,
) -> Result<Snapshot, StorageError> {
    if generation != data.privacy_generation
        || entry["id"]
            .as_str()
            .is_some_and(|id| data.deleted_sessions.contains(id))
    {
        return Ok(data.history.snapshot.clone());
    }
    upsert(data, entry)
}
