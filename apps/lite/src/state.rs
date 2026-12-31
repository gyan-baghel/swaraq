//! Choices the app makes for the user, kept apart from `config.toml` so the app never rewrites a
//! file the user edits by hand. Today that is only the language picked from the tray or the
//! language shortcut; it wins over the `language` setting until the user picks again. It is kept
//! together with the pack it was picked in, so it is never applied to a different pack.

use crate::asr::catalog::Pack;
use crate::config::{Config, Decoding};
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The pack `language` belongs to. Absent in files written by earlier versions, which only
    /// had the default pack.
    pub pack: Option<String>,
    pub language: Option<String>,
    /// How text is inserted, as chosen from the tray menu. It wins over the `decoding` setting
    /// until the user picks again, and does not depend on the pack.
    pub decoding: Option<Decoding>,
}

pub fn state_path() -> Result<PathBuf> {
    Ok(crate::paths::data_dir()?.join("state.toml"))
}

impl State {
    /// The state after choosing `language` in `pack`.
    pub fn chosen(pack: &Pack, language: &str) -> Self {
        Self::default().with_language(pack, language)
    }

    /// This state with `language` chosen in `pack`; the rest is kept.
    pub fn with_language(mut self, pack: &Pack, language: &str) -> Self {
        self.pack = Some(pack.id.to_owned());
        self.language = Some(language.to_owned());
        self
    }

    /// This state with the insertion mode chosen; the rest is kept.
    pub fn with_decoding(mut self, decoding: Decoding) -> Self {
        self.decoding = Some(decoding);
        self
    }

    /// The insertion mode to start in: the one chosen from the tray, else the setting.
    pub fn start_decoding(&self, config: &Config) -> Decoding {
        self.decoding.unwrap_or(config.decoding)
    }

    /// The remembered language, if it was chosen in `pack` and still exists in it. A language
    /// remembered from another pack is ignored, never reinterpreted.
    pub fn language_in(&self, pack: &Pack) -> Option<&'static str> {
        if self.pack.as_deref().is_some_and(|saved| saved != pack.id) {
            return None;
        }
        self.language
            .as_deref()
            .and_then(|code| pack.language_code(code))
    }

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

/// The language to start the daemon in. A language given on the command line wins and nothing is
/// remembered for it; otherwise the remembered one wins over the settings.
pub fn start_language(
    config: &Config,
    pack: &Pack,
    state: &State,
    from_command_line: bool,
) -> Result<&'static str> {
    let remembered = if from_command_line {
        None
    } else {
        state.language_in(pack)
    };
    remembered
        .or_else(|| config.language_code(pack))
        .ok_or_else(|| {
            Error::Config(format!(
                "language `{}` is not in pack `{}` (it has: {})",
                config.language,
                pack.id,
                pack.language_codes()
            ))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asr::catalog;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vanuku-dictate-state-{}-{name}",
            std::process::id()
        ));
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
        State::chosen(catalog::find("hi-mr-ur").unwrap(), "mr")
            .save(&file)
            .unwrap();
        let loaded = State::load(&file);
        assert_eq!(loaded.language.as_deref(), Some("mr"));
        assert_eq!(loaded.pack.as_deref(), Some("hi-mr-ur"));
    }

    #[test]
    fn a_language_from_another_pack_is_ignored() {
        let hindi = catalog::find("hi-mr-ur").unwrap();
        let english = catalog::find("en-es-it-pt").unwrap();
        let state = State::chosen(english, "es");
        assert_eq!(state.language_in(english), Some("es"));
        assert_eq!(state.language_in(hindi), None);
        // Even where the same code exists in both packs, a language chosen elsewhere is not used.
        let state = State::chosen(catalog::find("en-fa").unwrap(), "en");
        assert_eq!(state.language_in(english), None);
    }

    #[test]
    fn the_insertion_mode_is_remembered_and_wins_over_the_setting() {
        let live = Config::parse("decoding = \"live\"").unwrap();
        let plain = Config::default();
        assert_eq!(State::default().start_decoding(&live), Decoding::Live);
        assert_eq!(State::default().start_decoding(&plain), Decoding::OnRelease);
        let chosen = State::default().with_decoding(Decoding::OnRelease);
        assert_eq!(chosen.start_decoding(&live), Decoding::OnRelease);

        let file = temp("decoding");
        State::default()
            .with_decoding(Decoding::Live)
            .save(&file)
            .unwrap();
        assert_eq!(State::load(&file).decoding, Some(Decoding::Live));
    }

    #[test]
    fn choosing_a_language_keeps_the_insertion_mode_and_the_other_way_round() {
        let pack = catalog::find("hi-mr-ur").unwrap();
        let state = State::default()
            .with_decoding(Decoding::Live)
            .with_language(pack, "mr");
        assert_eq!(state.decoding, Some(Decoding::Live));
        assert_eq!(state.language.as_deref(), Some("mr"));
        let state = state.with_decoding(Decoding::OnRelease);
        assert_eq!(state.language.as_deref(), Some("mr"));
    }

    #[test]
    fn a_file_from_an_earlier_version_still_applies_to_its_pack() {
        let file = temp("legacy");
        std::fs::write(&file, "language = \"ur\"\n").unwrap();
        let state = State::load(&file);
        assert_eq!(
            state.language_in(catalog::find("hi-mr-ur").unwrap()),
            Some("ur")
        );
        assert_eq!(state.language_in(catalog::find("en-km").unwrap()), None);
    }

    #[test]
    fn the_start_language_prefers_the_command_line_then_the_remembered_one() {
        let pack = catalog::find("hi-mr-ur").unwrap();
        let config = Config::parse("language = \"mr\"").unwrap();
        let state = State::chosen(pack, "ur");
        assert_eq!(start_language(&config, pack, &state, false).unwrap(), "ur");
        assert_eq!(start_language(&config, pack, &state, true).unwrap(), "mr");
        assert_eq!(
            start_language(&config, pack, &State::default(), false).unwrap(),
            "mr"
        );
        // Remembered in another pack: the settings decide.
        let other = State::chosen(catalog::find("en-fa").unwrap(), "fa");
        assert_eq!(start_language(&config, pack, &other, false).unwrap(), "mr");
        // Nothing set at all: the pack's first language.
        assert_eq!(
            start_language(&Config::default(), pack, &State::default(), false).unwrap(),
            "hi"
        );
    }
}
