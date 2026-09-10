use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub emitted_chars: usize,
    pub uncertain: bool,
    pub active: bool,
    pub sequence: u64,
    pub retry_countdown: bool,
}
#[derive(Debug, Default)]
pub struct Receipt {
    pub emitted: usize,
    pub uncertain: bool,
    pub error: Option<String>,
}
impl Receipt {
    pub fn failed(message: impl ToString) -> Self {
        Self {
            error: Some(message.to_string()),
            ..Self::default()
        }
    }
}
/// The actor passes only the never-emitted suffix. No automatic clipboard fallback.
pub fn emit(text: &str, method: InsertMethod, cancel: &AtomicBool) -> Receipt {
    if cancel.load(Ordering::SeqCst) {
        return Receipt::failed("Insertion cancelled");
    }
    #[cfg(target_os = "linux")]
    {
        let _ = method;
        crate::insertion::uinput::type_controlled(text, cancel)
    }
    #[cfg(not(target_os = "linux"))]
    {
        match tauri::async_runtime::block_on(insertion::detect().insert(text, method)) {
            Ok(()) => Receipt {
                emitted: text.chars().count(),
                ..Receipt::default()
            },
            Err(e) => Receipt {
                uncertain: !matches!(
                    e,
                    InsertError::Unsupported(_)
                        | InsertError::SetupRequired(_)
                        | InsertError::PermissionDenied(_)
                ),
                error: Some(e.to_string()),
                ..Receipt::default()
            },
        }
    }
}
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCapability {
    pub available: bool,
    pub reason: &'static str,
}
pub fn capability() -> LiveCapability {
    // Enable a combination only after recorded-speech and actual target-app acceptance.
    // No model/backend combination in this checkout has that evidence yet.
    LiveCapability { available: false, reason: "Live phrase delivery is awaiting model and desktop verification. Final-on-stop remains available." }
}
