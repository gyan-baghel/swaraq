//! Where Swaraq Lite keeps its files.
//!
//! Models are data, not configuration, so they live in the data directory:
//! `~/.local/share/swaraq-lite` on Linux, `%APPDATA%\swaraq-lite` on Windows,
//! `~/Library/Application Support/swaraq-lite` on macOS. `SWARAQ_LITE_DATA` overrides it, which is
//! how the tests and the CI keep out of a real profile.

use crate::error::{Error, Result};
use std::path::PathBuf;

const APP: &str = "swaraq-lite";

pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("SWARAQ_LITE_DATA").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(dir));
    }
    dirs::data_dir()
        .map(|d| d.join(APP))
        .ok_or(Error::NoDataDir)
}

/// The directory holding every installed pack.
pub fn models_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("models"))
}
