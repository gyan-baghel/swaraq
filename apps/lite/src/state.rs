//! Choices the app makes for the user, kept apart from `config.toml` so the app never rewrites a
//! file the user edits by hand. Today that is only the language picked from the tray or the
//! language shortcut; it wins over the `language` setting until the user picks again.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub language: Option<String>,
}

pub fn state_path() -> Result<PathBuf> {
    Ok(crate::paths::data_dir()?.join("state.toml"))
}

impl State {
    /// The saved state, or the empty state if there is none or it cannot be read. A damaged state
    /// file must never stop dictation.
    pub fn load(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;
        }
        let text = toml::to_string(self).map_err(|e| Error::Other(e.to_string()))?;
        // Write beside the file and rename, so a crash never leaves half a file.
        let temp = path.with_extension("toml.part");
        std::fs::write(&temp, text)
            .map_err(|e| Error::io(format!("writing {}", temp.display()), e))?;
        std::fs::rename(&temp, path)
            .map_err(|e| Error::io(format!("replacing {}", path.display()), e))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("swaraq-lite-state-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("state.toml")
    }

    #[test]
    fn a_missing_or_broken_file_is_the_empty_state() {
        assert_eq!(
            State::load(Path::new("/nonexistent/state.toml")),
            State::default()
        );
        let file = temp("broken");
        std::fs::write(&file, "language = [").unwrap();
        assert_eq!(State::load(&file), State::default());
    }

    #[test]
    fn the_language_survives_a_round_trip() {
        let file = temp("round");
        State {
            language: Some("mr".into()),
        }
        .save(&file)
        .unwrap();
        assert_eq!(State::load(&file).language.as_deref(), Some("mr"));
    }
}
