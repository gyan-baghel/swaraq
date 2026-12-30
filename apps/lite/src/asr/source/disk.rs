//! Packs installed under the data directory: the only [`ModelSource`] for now.

use super::{ModelInput, ModelSource};
use crate::asr::catalog::{self, MODEL_FILE, VAD_FILE};
use crate::asr::install;
use crate::error::{Error, Result};
use std::path::PathBuf;

pub struct DiskSource {
    models_dir: PathBuf,
}

impl DiskSource {
    pub fn new(models_dir: PathBuf) -> Self {
        Self { models_dir }
    }
}

impl ModelSource for DiskSource {
    fn open(&self, pack_id: &str) -> Result<ModelInput> {
        let pack = catalog::find(pack_id).ok_or_else(|| Error::UnknownPack(pack_id.into()))?;
        if !install::is_installed(&self.models_dir, pack) {
            return Err(Error::NotInstalled(pack.id.into()));
        }
        let dir = install::pack_dir(&self.models_dir, pack);
        Ok(ModelInput::Files {
            asr: dir.join(MODEL_FILE),
            vad: dir.join(VAD_FILE),
        })
    }
}
