//! On-device speech-to-text backed by NVIDIA Nemotron / Parakeet ONNX models.
//!
//! Models are downloaded into the app data directory. The dictation coordinator
//! owns capture and session-scoped decoding; this module provides the catalog
//! and engine loaders. Audio stays on this device.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;

use futures_util::StreamExt;
use parakeet_rs::{Nemotron, ParakeetTDT, ParakeetUnified, Transcriber};
use serde::Serialize;
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

mod ctc;

const SAMPLE_RATE: u32 = 16_000;

/// Which parakeet-rs loader a model needs. The architectures expose
/// different Rust types, so the catalog records which one to construct.
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum Arch {
    Nemotron,
    Tdt,
    Unified,
    Ctc,
}

/// One downloadable model. `files` is a list of `(path within the HF repo,
/// filename on disk)` — the rename matters because parakeet-rs expects fixed
/// names but some repos publish quantized weights under `*.int8.onnx`.
pub(crate) struct ModelSpec {
    pub(crate) id: &'static str,
    pub(crate) label: &'static str,
    detail: &'static str,
    pub(crate) arch: Arch,
    repo: &'static str,
    files: &'static [(&'static str, &'static str)],
    bytes: u64,
    pub(crate) multilingual: bool,
}

/// The default is the int8 Nemotron: at ~892 MB it is the smallest build that
/// still gives Nemotron quality. The fp32 variants are ~2.5 GB because their
/// weights live in an external `encoder.onnx.data` blob.
const DEFAULT_MODEL: &str = "nemotron-en-int8";

const CATALOG: &[ModelSpec] = &[
    ModelSpec {
        id: "nemotron-en-int8",
        label: "Nemotron EN (int8)",
        detail: "English • quantized • recommended",
        arch: Arch::Nemotron,
        repo: "lokkju/nemotron-speech-streaming-en-0.6b-int8",
        files: &[
            ("encoder.onnx", "encoder.onnx"),
            ("decoder_joint.onnx", "decoder_joint.onnx"),
            ("tokenizer.model", "tokenizer.model"),
        ],
        bytes: 891_800_000,
        multilingual: false,
    },
    ModelSpec {
        id: "nemotron-en-int4",
        label: "Nemotron EN (int4)",
        detail: "English • compact streaming model",
        arch: Arch::Nemotron,
        repo: "lokkju/nemotron-speech-streaming-en-0.6b-int4",
        files: &[
            ("encoder.onnx", "encoder.onnx"),
            ("decoder_joint.onnx", "decoder_joint.onnx"),
            ("tokenizer.model", "tokenizer.model"),
        ],
        bytes: 662_300_000,
        multilingual: false,
    },
    ModelSpec {
        id: "nemotron-en",
        label: "Nemotron EN (fp32)",
        detail: "English • full precision",
        arch: Arch::Nemotron,
        repo: "altunenes/parakeet-rs",
        files: &[
            (
                "nemotron-speech-streaming-en-0.6b/encoder.onnx",
                "encoder.onnx",
            ),
            (
                "nemotron-speech-streaming-en-0.6b/encoder.onnx.data",
                "encoder.onnx.data",
            ),
            (
                "nemotron-speech-streaming-en-0.6b/decoder_joint.onnx",
                "decoder_joint.onnx",
            ),
            (
                "nemotron-speech-streaming-en-0.6b/tokenizer.model",
                "tokenizer.model",
            ),
        ],
        bytes: 2_514_400_000,
        multilingual: false,
    },
    ModelSpec {
        id: "nemotron-multi",
        label: "Nemotron 3.5 multilingual",
        detail: "40 languages • full precision",
        arch: Arch::Nemotron,
        repo: "altunenes/parakeet-rs",
        files: &[
            (
                "nemotron-3.5-asr-streaming-0.6b-onnx/encoder.onnx",
                "encoder.onnx",
            ),
            (
                "nemotron-3.5-asr-streaming-0.6b-onnx/encoder.onnx.data",
                "encoder.onnx.data",
            ),
            (
                "nemotron-3.5-asr-streaming-0.6b-onnx/decoder_joint.onnx",
                "decoder_joint.onnx",
            ),
            (
                "nemotron-3.5-asr-streaming-0.6b-onnx/tokenizer.model",
                "tokenizer.model",
            ),
        ],
        bytes: 2_594_600_000,
        multilingual: true,
    },
    ModelSpec {
        id: "parakeet-unified",
        label: "Parakeet Unified EN (int8)",
        detail: "English • offline + streaming",
        arch: Arch::Unified,
        repo: "bobNight/parakeet-unified-en-0.6b-onnx",
        files: &[
            ("encoder.int8.onnx", "encoder.onnx"),
            ("encoder.int8.onnx.data", "encoder.onnx.data"),
            ("decoder_joint.int8.onnx", "decoder_joint.onnx"),
            ("tokenizer.model", "tokenizer.model"),
        ],
        bytes: 663_100_000,
        multilingual: false,
    },
    ModelSpec {
        id: "parakeet-tdt",
        label: "Parakeet TDT v3",
        detail: "25 languages • auto-detect",
        arch: Arch::Tdt,
        repo: "istupakov/parakeet-tdt-0.6b-v3-onnx",
        files: &[
            ("encoder-model.onnx", "encoder-model.onnx"),
            ("encoder-model.onnx.data", "encoder-model.onnx.data"),
            ("decoder_joint-model.onnx", "decoder_joint-model.onnx"),
            ("vocab.txt", "vocab.txt"),
        ],
        bytes: 2_549_200_000,
        multilingual: true,
    },
    ModelSpec {
        id: "parakeet-110m-ctc-int8",
        label: "Parakeet 110M CTC (int8)",
        detail: "English • small download • final-on-stop",
        arch: Arch::Ctc,
        repo: "entropora/parakeet-ctc-110m-int8",
        files: &[
            ("encoder.int8.onnx", "encoder.int8.onnx"),
            ("tokens.txt", "tokens.txt"),
        ],
        bytes: 131_662_025,
        multilingual: false,
    },
];

/// Construct the right parakeet-rs loader for an architecture.
///
/// Shared with [`crate::dictation`] for session-owned buffered decoding.
pub(crate) fn load_engine(dir: &std::path::Path, arch: Arch) -> Result<Engine, String> {
    Ok(match arch {
        Arch::Ctc => Engine::Ctc(Box::new(ctc::Ctc::load(dir)?)),
        Arch::Nemotron => Engine::Nemotron(Box::new(
            Nemotron::from_pretrained(dir, None).map_err(|e| e.to_string())?,
        )),
        Arch::Tdt => Engine::Tdt(Box::new(
            ParakeetTDT::from_pretrained(dir, None).map_err(|e| e.to_string())?,
        )),
        Arch::Unified => Engine::Unified(Box::new(
            ParakeetUnified::from_pretrained(dir, None).map_err(|e| e.to_string())?,
        )),
    })
}

pub(crate) fn spec(id: &str) -> Result<&'static ModelSpec, String> {
    CATALOG
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| format!("Unknown model '{id}'"))
}

/// A loaded model. Nemotron has its own inherent API; TDT and Unified go
/// through parakeet-rs's `Transcriber` trait.
pub(crate) enum Engine {
    Ctc(Box<ctc::Ctc>),
    Nemotron(Box<Nemotron>),
    Tdt(Box<ParakeetTDT>),
    Unified(Box<ParakeetUnified>),
}

impl Engine {
    pub(crate) fn run(&mut self, samples: Vec<f32>, language: &str) -> Result<String, String> {
        match self {
            Engine::Ctc(model) => model.transcribe(&samples),
            Engine::Nemotron(model) => {
                // Only the multilingual checkpoint accepts a target language;
                // asking the English-only one is an error, so skip it there.
                // Set it on every run, including `auto` — the model is cached
                // across utterances, so a language chosen earlier would
                // otherwise stick after the user switches back to auto.
                if model.mode() == parakeet_rs::NemotronMode::Multilingual {
                    model.set_target_lang(language).map_err(|e| e.to_string())?;
                }
                model.reset();
                model.transcribe_audio(&samples).map_err(|e| e.to_string())
            }
            Engine::Tdt(model) => model
                .transcribe_samples(samples, SAMPLE_RATE, 1, None)
                .map(|r| r.text)
                .map_err(|e| e.to_string()),
            Engine::Unified(model) => model
                .transcribe_samples(samples, SAMPLE_RATE, 1, None)
                .map(|r| r.text)
                .map_err(|e| e.to_string()),
        }
    }
}

fn models_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app
        .path()
        .app_data_dir()
        .map_err(|e| format!("No app data directory: {e}"))?
        .join("models");
    fs::create_dir_all(&dir).map_err(|e| format!("Cannot create {}: {e}", dir.display()))?;
    Ok(dir)
}

pub(crate) fn model_dir(app: &AppHandle, id: &str) -> Result<PathBuf, String> {
    Ok(models_dir(app)?.join(id))
}

/// A model counts as installed only when every file it needs is present, so a
/// half-finished download never looks usable.
pub(crate) fn is_installed(app: &AppHandle, m: &ModelSpec) -> bool {
    match model_dir(app, m.id) {
        Ok(dir) => m.files.iter().all(|(_, local)| dir.join(local).is_file()),
        Err(_) => false,
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelInfo {
    id: &'static str,
    label: &'static str,
    detail: &'static str,
    bytes: u64,
    multilingual: bool,
    installed: bool,
    is_default: bool,
    /// Whether this model can drive live dictation. Only the Nemotron
    /// checkpoints are cache-aware streaming models; TDT and Unified decode a
    /// finished utterance in one pass and cannot emit partials.
    streaming: bool,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase", tag = "event")]
pub enum DownloadProgress {
    Started { total: u64 },
    Progress { received: u64, total: u64 },
    Done,
    Failed { message: String },
}

/// The catalog plus on-disk state, for the settings UI.
#[tauri::command]
pub fn list_models(app: AppHandle) -> Vec<ModelInfo> {
    CATALOG
        .iter()
        .map(|m| ModelInfo {
            id: m.id,
            label: m.label,
            detail: m.detail,
            bytes: m.bytes,
            multilingual: m.multilingual,
            installed: is_installed(&app, m),
            is_default: m.id == DEFAULT_MODEL,
            streaming: m.arch == Arch::Nemotron,
        })
        .collect()
}

/// Languages the given model accepts. Empty means "not selectable".
#[tauri::command]
pub fn model_languages(id: String) -> Result<Vec<String>, String> {
    let m = spec(&id)?;
    if !m.multilingual {
        return Ok(Vec::new());
    }
    // Locale-style tags (`en-US`), not ISO-639 — that is what Nemotron's
    // prompt dictionary is keyed on.
    Ok(LANGUAGES.iter().map(|s| s.to_string()).collect())
}

/// The subset of Nemotron 3.5's prompt dictionary NVIDIA lists as
/// transcription-ready, plus `auto`. The model has slots for ~85 locales, but
/// the rest are documented as needing fine-tuning to reach production quality.
const LANGUAGES: &[&str] = &[
    "auto", "en-US", "en-GB", "es-ES", "es-US", "fr-FR", "fr-CA", "de-DE", "it-IT", "pt-BR",
    "pt-PT", "nl-NL", "pl-PL", "ru-RU", "uk-UA", "cs-CZ", "sv-SE", "da-DK", "nb-NO", "fi-FI",
    "el-GR", "tr-TR", "ar-AR", "he-IL", "hi-IN", "bn-IN", "ta-IN", "te-IN", "ja-JP", "ko-KR",
    "zh-CN", "zh-TW", "vi-VN", "th-TH", "id-ID", "ms-MY",
];

/// Stream a model's files into the app data directory, reporting bytes as they
/// land. Each file is written to `<name>.part` and renamed on completion, so an
/// interrupted download can never be mistaken for an installed model.
#[tauri::command]
pub async fn download_model(
    app: AppHandle,
    id: String,
    on_progress: Channel<DownloadProgress>,
) -> Result<(), String> {
    let m = spec(&id)?;
    let dir = model_dir(&app, &id)?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let result = download_all(m, &dir, &on_progress).await;
    match &result {
        Ok(()) => {
            let _ = on_progress.send(DownloadProgress::Done);
        }
        Err(message) => {
            let _ = on_progress.send(DownloadProgress::Failed {
                message: message.clone(),
            });
        }
    }
    result
}

async fn download_all(
    m: &ModelSpec,
    dir: &std::path::Path,
    on_progress: &Channel<DownloadProgress>,
) -> Result<(), String> {
    let client = reqwest::Client::new();
    let _ = on_progress.send(DownloadProgress::Started { total: m.bytes });

    let mut received: u64 = 0;
    for (remote, local) in m.files {
        let target = dir.join(local);
        if target.is_file() {
            received += target.metadata().map(|md| md.len()).unwrap_or(0);
            let _ = on_progress.send(DownloadProgress::Progress {
                received,
                total: m.bytes,
            });
            continue;
        }

        let url = format!("https://huggingface.co/{}/resolve/main/{}", m.repo, remote);
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Request for {local} failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Download of {local} failed: {e}"))?;

        let part = dir.join(format!("{local}.part"));
        let mut file = fs::File::create(&part).map_err(|e| format!("Cannot write {local}: {e}"))?;
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("Transfer of {local} interrupted: {e}"))?;
            file.write_all(&chunk)
                .map_err(|e| format!("Cannot write {local}: {e}"))?;
            received += chunk.len() as u64;
            let _ = on_progress.send(DownloadProgress::Progress {
                received,
                total: m.bytes.max(received),
            });
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        fs::rename(&part, &target).map_err(|e| format!("Cannot finalize {local}: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
pub fn delete_model(app: AppHandle, id: String) -> Result<(), String> {
    let model = spec(&id)?;
    let dir = model_dir(&app, model.id)?;
    if dir.exists() {
        fs::remove_dir_all(&dir).map_err(|e| format!("could not delete model: {e}"))?;
    }
    Ok(())
}
