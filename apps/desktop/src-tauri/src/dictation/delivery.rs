use super::*;
#[cfg(not(target_os = "linux"))]
use crate::insertion::InsertError;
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
#[derive(Clone, Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LiveCapability {
    pub available: bool,
    pub code: &'static str,
    pub reason: &'static str,
}
#[derive(Debug, PartialEq, Eq)]
struct Configuration<'a> {
    model: &'a str,
    backend: &'a str,
    session: &'a str,
    desktop: &'a str,
    layout: &'a str,
}
// Add exact combinations only alongside reproducible native acceptance evidence.
// Neither environment variables nor saved user settings can bypass this list.
const VERIFIED: &[Configuration<'static>] = &[];
fn evaluate(
    config: &Configuration<'_>,
    installed: bool,
    streaming: bool,
    layout_supported: bool,
    input_ready: bool,
    verified: &[Configuration<'_>],
) -> LiveCapability {
    let (code, reason) = if !installed {
        (
            "model_missing",
            "Download the selected model before using live delivery.",
        )
    } else if !streaming {
        ("model_unsupported", "This model has not been approved for streaming delivery. Final-on-stop remains available.")
    } else if config.backend != "linux-uinput" {
        (
            "backend_unverified",
            "Live delivery has not been verified for this input backend.",
        )
    } else if !layout_supported {
        ("layout_unsupported", "Live typing requires a supported US keyboard layout. Final-on-stop results remain available to copy.")
    } else if !input_ready {
        (
            "input_unavailable",
            "Enable keyboard input access before using live delivery.",
        )
    } else if !verified.contains(config) {
        ("combination_unverified", "Live delivery is awaiting model and desktop verification. Final-on-stop remains available.")
    } else {
        (
            "available",
            "Finalized phrases are typed into the currently focused application.",
        )
    };
    LiveCapability {
        available: code == "available",
        code,
        reason,
    }
}
pub fn capability(app: &AppHandle, settings: &Value) -> LiveCapability {
    let model = settings["model"].as_str().unwrap_or_default();
    let spec = crate::transcribe::spec(model).ok();
    let installed = spec.is_some_and(|m| crate::transcribe::is_installed(app, m));
    let streaming = spec.is_some_and(|m| m.arch == crate::transcribe::Arch::Nemotron);
    #[cfg(target_os = "linux")]
    let (backend, layout, supported, ready) = {
        let status = crate::insertion::setup::status();
        (
            "linux-uinput",
            status.layout.unwrap_or_default(),
            status.layout_supported,
            status.writable,
        )
    };
    #[cfg(not(target_os = "linux"))]
    let (backend, layout, supported, ready) = (std::env::consts::OS, String::new(), false, false);
    let verified = VERIFIED;
    evaluate(
        &Configuration {
            model,
            backend,
            layout: &layout,
            session: &std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
            desktop: &std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        },
        installed,
        streaming,
        supported,
        ready,
        verified,
    )
}
