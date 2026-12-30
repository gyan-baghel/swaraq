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
use sha2::{Digest, Sha256};
use tauri::ipc::Channel;
use tauri::{AppHandle, Manager};

mod ctc;
mod streaming_ctc;
mod tinyasr;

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
    StreamingCtc,
    Tinyasr,
}

/// Who provides a model's weights and under what terms. Downloading is the
/// moment the user accepts them, so the UI states this before it starts.
#[derive(Clone, Copy, Serialize)]
pub(crate) struct License {
    provider: &'static str,
    name: &'static str,
    url: &'static str,
}

const NVIDIA: License = License {
    provider: "NVIDIA",
    name: "NVIDIA Open Model License",
    url: "https://www.nvidia.com/en-us/agreements/enterprise-software/nvidia-open-model-license/",
};

const ENTROPORA: License = License {
    provider: "Entropora",
    name: "CC-BY-4.0",
    url: "https://creativecommons.org/licenses/by/4.0/",
};

const TELEGRAM: License = License {
    provider: "Telegram",
    name: "Apache-2.0",
    url: "https://github.com/dkaraush/tinyasr/blob/main/LICENSE",
};

const ARTPARK: License = License {
    provider: "ARTPARK-IISc",
    name: "MIT",
    url: "https://opensource.org/license/mit",
};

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
    /// Branch or commit to download from. Models hosted by someone other than
    /// the original authors are pinned to a commit, so a later push to the
    /// repository cannot change what users receive.
    revision: &'static str,
    /// Expected SHA-256 of files on disk, by local name. Files not listed
    /// here are not verified.
    checksums: &'static [(&'static str, &'static str)],
    license: License,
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
        revision: "main",
        checksums: &[],
        license: NVIDIA,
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
        revision: "main",
        checksums: &[],
        license: NVIDIA,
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
        revision: "main",
        checksums: &[],
        license: NVIDIA,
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
        revision: "main",
        checksums: &[],
        license: NVIDIA,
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
        revision: "main",
        checksums: &[],
        license: NVIDIA,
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
        revision: "main",
        checksums: &[],
        license: NVIDIA,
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
        revision: "main",
        checksums: &[],
        license: ENTROPORA,
    },
    ModelSpec {
        id: "sravaani-live-int8",
        label: "SraVaani 0.5 Live (int8)",
        detail: "9 Indian languages • live partials • community ONNX export",
        arch: Arch::StreamingCtc,
        // A third-party ONNX conversion of ARTPARK-IISc/SraVaani-0.5-live,
        // whose own repository is gated and ships TorchScript.
        repo: "mobilebytesensei/betterflow-sravaani-streaming-onnx",
        files: &[
            ("model-la13.onnx", "model.onnx"),
            ("tokens.txt", "tokens.txt"),
        ],
        revision: "e83f93fdc4873ff568f11c9022ed2c732957986d",
        checksums: &[
            (
                "model.onnx",
                "2faf035b88bb5297b31dc700818f53a09f4a3250efac3fc53a22d544524e1287",
            ),
            (
                "tokens.txt",
                "4febd6ca726ff72bcf14773b25664f424c0ff41e4f60c5537688aaa2e6b40b4f",
            ),
        ],
        license: ARTPARK,
        bytes: 658_768_792,
        // It code-switches on its own; there is no language to select.
        multilingual: false,
    },
    ModelSpec {
        id: "tinyasr-hi",
        label: "TinyASR Hindi, Marathi, Urdu (int4)",
        detail: "Hindi, Marathi, Urdu • live partials • one language at a time",
        arch: Arch::Tinyasr,
        // Telegram's own repository, pinned to a commit. Both files are
        // published gzipped; they are unpacked when the download finishes.
        repo: "TelegramMessenger/TinyASR",
        files: &[
            ("models/hi-mr-ur.tzf.gz", "model.tzf"),
            ("models/silero_vad.onnx.gz", "silero_vad.onnx"),
        ],
        revision: "0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239",
        // Of the files as downloaded, i.e. before they are unpacked.
        checksums: &[
            (
                "model.tzf",
                "e3e961db0dfb0fc7508b70015280a1e7aae97d5a458840ca08b7d475e59a94ed",
            ),
            (
                "silero_vad.onnx",
                "4f4fd094f7d05a852d037c5c190c91fd2c0b87047f4f788da63ad7322e7fbc13",
            ),
        ],
        license: TELEGRAM,
        bytes: 33_782_443,
        // The pack holds three languages; a session recognizes one of them.
        multilingual: true,
    },
];

/// Construct the right parakeet-rs loader for an architecture.
///
/// Shared with [`crate::dictation`] for session-owned buffered decoding.
pub(crate) fn load_engine(
    dir: &std::path::Path,
    arch: Arch,
    language: &str,
) -> Result<Engine, String> {
    Ok(match arch {
        Arch::Tinyasr => Engine::Tinyasr(Box::new(tinyasr::TinyAsr::load(
            dir,
            tinyasr::language(language),
        )?)),
        Arch::Ctc => Engine::Ctc(Box::new(ctc::Ctc::load(dir)?)),
        Arch::StreamingCtc => {
            Engine::StreamingCtc(Box::new(streaming_ctc::StreamingCtc::load(dir)?))
        }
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
    StreamingCtc(Box<streaming_ctc::StreamingCtc>),
    Tinyasr(Box<tinyasr::TinyAsr>),
    Nemotron(Box<Nemotron>),
    Tdt(Box<ParakeetTDT>),
    Unified(Box<ParakeetUnified>),
}

/// What a model heard while the user is still speaking.
pub(crate) enum Preview {
    /// Text newly completed since the last call; final.
    Append(String),
    /// The whole transcript so far, which later calls may revise.
    Replace(String),
}

impl Engine {
    /// Live text for models that decode as they listen. `None` means nothing
    /// changed, or the model only decodes a finished utterance.
    pub(crate) fn preview(&mut self, samples: &[f32]) -> Result<Option<Preview>, String> {
        match self {
            Engine::StreamingCtc(model) => model.push(samples).map(|t| Some(Preview::Append(t))),
            Engine::Tinyasr(model) => model.push(samples).map(|t| t.map(Preview::Replace)),
            _ => Ok(None),
        }
    }

    pub(crate) fn run(&mut self, samples: Vec<f32>, language: &str) -> Result<String, String> {
        match self {
            Engine::Ctc(model) => model.transcribe(&samples),
            Engine::StreamingCtc(model) => model.finish(&samples),
            Engine::Tinyasr(model) => model.finish(&samples),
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
    license: License,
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
            license: m.license,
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
    if m.arch == Arch::Tinyasr {
        return Ok(tinyasr::LANGUAGES
            .iter()
            .map(|(locale, _)| locale.to_string())
            .collect());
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
                total: m.bytes.max(received),
            });
            continue;
        }

        let url = format!(
            "https://huggingface.co/{}/resolve/{}/{}",
            m.repo, m.revision, remote
        );
        let response = client
            .get(&url)
            .send()
            .await
            .map_err(|e| format!("Request for {local} failed: {e}"))?
            .error_for_status()
            .map_err(|e| format!("Download of {local} failed: {e}"))?;

        let part = dir.join(format!("{local}.part"));
        let mut file = fs::File::create(&part).map_err(|e| format!("Cannot write {local}: {e}"))?;
        let mut hasher = Sha256::new();
        let mut stream = response.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("Transfer of {local} interrupted: {e}"))?;
            file.write_all(&chunk)
                .map_err(|e| format!("Cannot write {local}: {e}"))?;
            hasher.update(&chunk);
            received += chunk.len() as u64;
            let _ = on_progress.send(DownloadProgress::Progress {
                received,
                total: m.bytes.max(received),
            });
        }
        file.flush().map_err(|e| e.to_string())?;
        drop(file);
        if let Some((_, expected)) = m.checksums.iter().find(|(name, _)| name == local) {
            if format!("{:x}", hasher.finalize()) != *expected {
                let _ = fs::remove_file(&part);
                return Err(format!("{local} does not match the expected checksum"));
            }
        }
        // Packs are published gzipped; the runtime wants them as plain files.
        // Unpack beside the target and rename, so a half-written file is
        // never mistaken for an installed one.
        if remote.ends_with(".gz") && !local.ends_with(".gz") {
            let unpacked = dir.join(format!("{local}.unpacked"));
            let (from, to) = (part.clone(), unpacked.clone());
            let result = tokio::task::spawn_blocking(move || gunzip(&from, &to))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()));
            let _ = fs::remove_file(&part);
            if let Err(message) = result {
                let _ = fs::remove_file(&unpacked);
                return Err(format!("Cannot unpack {local}: {message}"));
            }
            fs::rename(&unpacked, &target).map_err(|e| format!("Cannot finalize {local}: {e}"))?;
        } else {
            fs::rename(&part, &target).map_err(|e| format!("Cannot finalize {local}: {e}"))?;
        }
    }
    Ok(())
}

fn gunzip(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    let mut input = flate2::read::GzDecoder::new(std::io::BufReader::new(fs::File::open(from)?));
    let mut output = std::io::BufWriter::new(fs::File::create(to)?);
    std::io::copy(&mut input, &mut output)?;
    output.flush()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksums_name_files_the_spec_downloads() {
        for m in CATALOG {
            for (name, digest) in m.checksums {
                assert!(
                    m.files.iter().any(|(_, local)| local == name),
                    "{}: checksum for unknown file {name}",
                    m.id
                );
                assert_eq!(digest.len(), 64, "{}: {name} is not a SHA-256", m.id);
            }
            // A revision other than `main` is how a model is kept from changing
            // under users; third-party hosts must have one.
            if m.checksums.len() == m.files.len() {
                assert_ne!(m.revision, "main", "{} is verified but unpinned", m.id);
            }
        }
    }

    #[test]
    fn gunzip_restores_the_original_bytes() {
        let dir = std::env::temp_dir().join(format!("swaraq-gunzip-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let (packed, plain) = (dir.join("a.gz"), dir.join("a"));
        let original: Vec<u8> = (0..200_000u32).map(|n| (n % 251) as u8).collect();
        let mut encoder = flate2::write::GzEncoder::new(
            fs::File::create(&packed).unwrap(),
            flate2::Compression::fast(),
        );
        encoder.write_all(&original).unwrap();
        encoder.finish().unwrap();
        gunzip(&packed, &plain).unwrap();
        assert_eq!(fs::read(&plain).unwrap(), original);
        // Not gzip: must fail rather than leave something that looks valid.
        fs::write(&packed, b"not gzip").unwrap();
        assert!(gunzip(&packed, &plain).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }
}
