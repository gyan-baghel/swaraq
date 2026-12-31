//! One error type for the crate. Modules return it, `main` prints it.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{what}: {source}")]
    Io {
        what: String,
        #[source]
        source: std::io::Error,
    },

    #[error("download failed: {0}")]
    Fetch(String),

    #[error("checksum mismatch for {file}: expected {expected}, got {actual}")]
    Checksum {
        file: String,
        expected: String,
        actual: String,
    },

    #[error("unpacking {file} failed: {source}")]
    Unpack {
        file: String,
        #[source]
        source: std::io::Error,
    },

    #[error("unknown language pack `{0}`; `vanuku-dictate models` lists the packs")]
    UnknownPack(String),

    #[error("language pack `{0}` is not installed; run `vanuku-dictate models install {0}`")]
    NotInstalled(String),

    #[error("language `{language}` is not in pack `{pack}` (it has: {available})")]
    UnknownLanguage {
        language: String,
        pack: String,
        available: String,
    },

    #[error("cannot load the model: {0}")]
    Model(String),

    #[error("recognition failed: {0}")]
    Recognition(String),

    #[error("cannot read audio {path}: {reason}")]
    Audio { path: PathBuf, reason: String },

    #[error("settings: {0}")]
    Config(String),

    #[error("desktop portal: {0}")]
    Portal(String),

    #[error("{0}")]
    Other(String),

    #[error("microphone: {0}")]
    Capture(String),

    #[error("no data directory is available on this system; set VANUKU_DICTATE_DATA")]
    NoDataDir,
}

pub type Result<T> = std::result::Result<T, Error>;

impl Error {
    pub(crate) fn io(what: impl Into<String>, source: std::io::Error) -> Self {
        Error::Io {
            what: what.into(),
            source,
        }
    }
}
