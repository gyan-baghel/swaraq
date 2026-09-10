use crate::storage::{self, Data, Snapshot, StorageError, Store};
use serde_json::{json, Value};

pub fn defaults() -> Value {
    json!({
        "model": "nemotron-en-int8", "language": "auto", "microphoneId": "default",
        "confirmDiscard": true, "showHud": true, "historyEnabled": false,
        "insertMethod": "type", "outputFormatting": "verbatim", "customVocabulary": [],
        "holdKey": "right-ctrl", "historyRetentionDays": 30, "appearance": "system", "deliveryMode": "final-on-stop"
    })
}
fn valid(key: &str, value: &Value) -> bool {
    match key {
        "model" | "language" | "microphoneId" => value.as_str().is_some_and(|s| !s.is_empty()),
        "confirmDiscard" | "showHud" | "historyEnabled" => value.is_boolean(),
        "deliveryMode" => matches!(value.as_str(), Some("final-on-stop" | "live-phrases")),
        "insertMethod" => matches!(value.as_str(), Some("paste" | "type")),
        "outputFormatting" => matches!(value.as_str(), Some("verbatim" | "sentence")),
        "holdKey" => matches!(
            value.as_str(),
            Some("right-ctrl" | "right-alt" | "caps-lock")
        ),
        "appearance" => matches!(value.as_str(), Some("system" | "light" | "dark")),
        "historyRetentionDays" => value.is_null() || matches!(value.as_i64(), Some(7 | 30 | 90)),
        "customVocabulary" => value.as_array().is_some_and(|items| {
            items.iter().all(|v| {
                v["id"].is_string()
                    && v["source"].as_str().is_some_and(|s| !s.trim().is_empty())
                    && v["replacement"].is_string()
            })
        }),
        _ => true, // Preserve extension fields from supported storage versions.
    }
}
fn normalize(value: Value, strict: bool) -> Result<(Value, Vec<String>), StorageError> {
    let object = value.as_object().ok_or_else(|| {
        StorageError::new("validate", "invalid_data", "Settings must be an object")
    })?;
    let mut next = defaults();
    let mut warnings = vec![];
    for (key, value) in object {
        if valid(key, value) {
            next[key] = value.clone();
        } else if strict {
            return Err(StorageError::new(
                "validate",
                "invalid_data",
                format!("Invalid setting: {key}"),
            ));
        } else {
            if key == "customVocabulary" {
                if let Some(entries) = value.as_array() {
                    next[key] = Value::Array(
                        entries
                            .iter()
                            .filter(|entry| valid(key, &json!([entry])))
                            .cloned()
                            .collect(),
                    );
                }
            }
            warnings.push(format!("Repaired invalid setting: {key}"));
        }
    }
    if crate::transcribe::spec(next["model"].as_str().unwrap_or_default()).is_err() {
        next["model"] = defaults()["model"].clone();
        warnings.push("Selected model is no longer in the catalog; restored default".into());
    }
    Ok((next, warnings))
}
pub fn apply(store: &mut Store) {
    let key = store.snapshot.value["holdKey"]
        .as_str()
        .unwrap_or("right-ctrl");
    match crate::hotkey::set_hold_key(key.to_string()) {
        Ok(()) => {
            store.snapshot.applied_hold_key = Some(key.into());
            store.snapshot.application_error = None;
        }
        Err(e) => {
            store.snapshot.application_error =
                Some(StorageError::new("apply", "native_apply_failed", e))
        }
    }
    store.snapshot.revision += 1;
}
pub fn load(store: &mut Store) {
    match store.load().and_then(|value| normalize(value, false)) {
        Ok((value, warnings)) => {
            store.snapshot.value = value;
            store.snapshot.warnings = warnings;
            if let Err(e) = store.preserve_original() {
                store.fail(e);
                return;
            }
            store.snapshot.ready = true;
            apply(store);
            store.save();
        }
        Err(e) => {
            store.snapshot.ready = false;
            store.fail(e);
        }
    }
}
#[tauri::command]
pub async fn settings_snapshot(app: tauri::AppHandle) -> Result<Snapshot, StorageError> {
    storage::run(app, |data| Ok(data.settings.snapshot.clone())).await
}
#[tauri::command]
pub async fn settings_update(
    app: tauri::AppHandle,
    patch: Value,
) -> Result<Snapshot, StorageError> {
    storage::run(app, move |data| update(data, patch)).await
}
pub(crate) fn update(data: &mut Data, patch: Value) -> Result<Snapshot, StorageError> {
    let store = &mut data.settings;
    store.require_ready()?;
    let patch = patch.as_object().ok_or_else(|| {
        StorageError::new("update", "invalid_data", "Settings patch must be an object")
    })?;
    let mut next = store.snapshot.value.clone();
    for (key, value) in patch {
        next[key] = value.clone();
    }
    let (next, warnings) = normalize(next, true)?;
    let apply_key = next["holdKey"] != store.snapshot.value["holdKey"];
    let disable_history =
        store.snapshot.value["historyEnabled"] == true && next["historyEnabled"] == false;
    store.snapshot.value = next;
    store.snapshot.warnings = warnings;
    if patch.contains_key("appearance") {
        store.root["appearanceImported"] = json!(true);
    }
    if apply_key {
        apply(store);
    }
    store.save();
    if disable_history {
        data.privacy_generation += 1;
    }
    crate::history::prune(data, chrono::Utc::now());
    Ok(data.settings.snapshot.clone())
}

#[tauri::command]
pub async fn settings_reset(app: tauri::AppHandle) -> Result<Snapshot, StorageError> {
    settings_update(app, defaults()).await
}
#[tauri::command]
pub async fn settings_retry(
    app: tauri::AppHandle,
    operation: String,
) -> Result<Snapshot, StorageError> {
    storage::run(app, move |data| {
        let store = &mut data.settings;
        match operation.as_str() {
            "load" if !store.snapshot.ready => load(store),
            "save" => {
                store.require_ready()?;
                store.save();
            }
            "apply" => {
                store.require_ready()?;
                apply(store);
            }
            _ => {
                return Err(StorageError::new(
                    "retry",
                    "invalid_data",
                    "Invalid retry operation",
                ))
            }
        }
        crate::history::prune(data, chrono::Utc::now());
        Ok(data.settings.snapshot.clone())
    })
    .await
}
#[tauri::command]
pub async fn settings_import_appearance(
    app: tauri::AppHandle,
    appearance: String,
) -> Result<Snapshot, StorageError> {
    storage::run(app, move |data| {
        import_appearance(&mut data.settings, appearance)
    })
    .await
}
pub(crate) fn import_appearance(
    store: &mut Store,
    appearance: String,
) -> Result<Snapshot, StorageError> {
    store.require_ready()?;
    if !valid("appearance", &json!(appearance)) {
        return Err(StorageError::new(
            "import",
            "invalid_data",
            "Invalid appearance",
        ));
    }
    if store.root["appearanceImported"] != true {
        store.snapshot.value["appearance"] = json!(appearance);
        store.root["appearanceImported"] = json!(true);
        store.save();
    }
    Ok(store.snapshot.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validation_rejects_bad_patch_and_restores_legacy_defaults() {
        assert!(normalize(json!({"historyEnabled":"yes"}), true).is_err());
        let (value, warnings) =
            normalize(json!({"historyEnabled":"yes", "language":"fr"}), false).unwrap();
        assert_eq!(value["historyEnabled"], false);
        assert_eq!(value["language"], "fr");
        assert_eq!(warnings.len(), 1);
    }
    #[test]
    fn default_contract_matches_frontend_fixture() {
        let expected: Value =
            serde_json::from_str(include_str!("../../tests/fixtures/settings-defaults.json"))
                .unwrap();
        assert_eq!(defaults(), expected);
    }
    #[test]
    fn legacy_settings_fill_missing_fields_and_preserve_unknown_fields() {
        let (value, warnings) = normalize(
            json!({"model":"small", "punctuation":true, "showHud":false}),
            false,
        )
        .unwrap();
        assert_eq!(value["model"], defaults()["model"]);
        assert_eq!(value["insertMethod"], defaults()["insertMethod"]);
        assert_eq!(
            value["historyRetentionDays"],
            defaults()["historyRetentionDays"]
        );
        assert_eq!(value["punctuation"], true);
        assert_eq!(value["showHud"], false);
        assert!(!warnings.is_empty());
        assert!(normalize(Value::Null, false).is_err());
        assert!(normalize(json!("malformed"), false).is_err());
    }

    #[test]
    fn migration_keeps_valid_vocabulary_but_new_invalid_patches_are_rejected() {
        let good = json!({"id":"a", "source":"swar aq", "replacement":"Swaraq"});
        let input =
            json!({"customVocabulary":[good, {"id":"b", "source":" ", "replacement":"bad"}, null]});
        let (value, warnings) = normalize(input.clone(), false).unwrap();
        assert_eq!(value["customVocabulary"], json!([good]));
        assert!(!warnings.is_empty());
        assert!(normalize(input, true).is_err());
    }
}
