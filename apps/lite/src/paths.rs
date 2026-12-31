//! Where Vanuku Dictate keeps its files.
//!
//! Models are data, not configuration, so they live in the data directory:
//! `~/.local/share/vanuku-dictate` on Linux, `%APPDATA%\vanuku-dictate` on Windows,
//! `~/Library/Application Support/vanuku-dictate` on macOS. `VANUKU_DICTATE_DATA` overrides it, which is
//! how the tests and the CI keep out of a real profile.

use crate::error::{Error, Result};
use std::path::PathBuf;

const APP: &str = "vanuku-dictate";

pub fn data_dir() -> Result<PathBuf> {
    if let Some(dir) = std::env::var_os("VANUKU_DICTATE_DATA").filter(|v| !v.is_empty()) {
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
