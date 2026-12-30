//! Where a loadable model comes from.

mod disk;
pub use disk::DiskSource;

use crate::error::Result;
use std::path::PathBuf;

/// What the engine needs, however it was obtained.
pub enum ModelInput {
    /// Uncompressed files on disk; TinyASR streams the model from them.
    Files { asr: PathBuf, vad: PathBuf },
}

pub trait ModelSource {
    /// The input for a pack, or [`crate::Error::NotInstalled`].
    fn open(&self, pack_id: &str) -> Result<ModelInput>;
}
