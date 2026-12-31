//! The user's settings: `~/.config/vanuku-dictate/config.toml`.
//!
//! The file is optional. Every key has a default, and an unknown key is an error rather than being
//! ignored, so a typo cannot silently do nothing. The app never rewrites this file; choices it
//! makes itself belong in a separate state file (docs/Architecture.md).

use crate::asr::catalog::{self, Pack};
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Which key combination is sent to paste. Terminals want the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum PasteKey {
    #[serde(rename = "ctrl+v")]
    CtrlV,
    #[serde(rename = "ctrl+shift+v")]
    CtrlShiftV,
}

/// When speech is recognised. The text is inserted after the key is released in both modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
pub enum Decoding {
    /// Recognise the whole recording when the key is released.
    #[serde(rename = "on-release")]
    OnRelease,
    /// Recognise while speaking, so little is left to do at the release.
    #[serde(rename = "live")]
    Live,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Language pack to use. See `vanuku-dictate models`.
    pub pack: String,
    /// Language inside the pack (`hi`, `mr` or `ur` for the default pack). Empty means the first
    /// language of the pack.
    pub language: String,
    /// The shortcut to suggest to the desktop, in XDG syntax. The desktop asks the user and may
    /// keep a different one.
    pub trigger: String,
    /// The paste key combination used by `trigger`.
    pub paste: PasteKey,
    /// A second shortcut that dictates the same way but pastes with Ctrl+Shift+V, for terminals.
    /// Empty turns it off.
    pub terminal_trigger: String,
    /// Put the previous clipboard text back after pasting.
    pub restore_clipboard: bool,
    /// Throws away the recording or dictation in progress. Empty turns it off.
    pub cancel_trigger: String,
    /// Switches to the next language of the pack. Empty turns it off.
    pub language_trigger: String,
    /// Show a status icon with a language menu, where the desktop has a tray.
    pub tray: bool,
    /// Presses shorter than this are treated as accidents and discarded.
    pub min_hold_ms: u64,
    /// Longest recording, in seconds.
    pub max_seconds: u32,
    /// Pause between setting the clipboard and pasting, in milliseconds.
    pub paste_delay_ms: u64,
    /// Show desktop notifications for readiness and errors.
    pub notifications: bool,
    /// When speech is recognised: after the key is released, or while the user speaks (the text is
    /// inserted after the release either way).
    pub decoding: Decoding,
    /// With `decoding = "live"`, show the words that are not final yet where the platform can.
    pub partial_text: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pack: catalog::DEFAULT_PACK.into(),
            language: String::new(),
            trigger: "CTRL+ALT+space".into(),
            paste: PasteKey::CtrlV,
            terminal_trigger: "CTRL+ALT+SHIFT+space".into(),
            restore_clipboard: true,
            cancel_trigger: "CTRL+ALT+Escape".into(),
            language_trigger: "CTRL+ALT+L".into(),
            tray: true,
            min_hold_ms: 300,
            max_seconds: 120,
            paste_delay_ms: 100,
            notifications: true,
            decoding: Decoding::OnRelease,
            partial_text: true,
        }
    }
}

/// The file written by `setup`, so every option is discoverable.
pub const DEFAULT_FILE: &str = r#"# Vanuku Dictate settings. Every line is optional; these are the defaults.
# Restart `vanuku-dictate run` after changing anything.

# Language pack: `vanuku-dictate models` lists them all (hi-mr-ur, en-es-it-pt, en-fa, ...). Run
# `vanuku-dictate models install <pack>` or `vanuku-dictate setup` to download one.
pack = "hi-mr-ur"

# The language inside the pack, as `vanuku-dictate models` shows it (hi, mr or ur for the default
# pack). Leave it out for the first language of the pack.
# language = "hi"

# The shortcut to suggest to the desktop, in XDG syntax. The desktop asks you to confirm it, and
# you can change it later in its own settings. Hold it to speak; release it to insert the text.
trigger = "CTRL+ALT+space"

# What to press to paste the text after `trigger`: "ctrl+v", or "ctrl+shift+v".
paste = "ctrl+v"

# A second shortcut that always pastes with Ctrl+Shift+V, for terminals. Hold it instead of
# `trigger` when the cursor is in a terminal. Leave it empty ("") to turn it off.
terminal_trigger = "CTRL+ALT+SHIFT+space"

# After pasting, put back whatever text was on the clipboard before. Images and other non-text
# clipboard contents cannot be restored; the dictated text stays there in that case.
restore_clipboard = true

# Throws away what is being recorded or recognised, so nothing is pasted. "" turns it off.
cancel_trigger = "CTRL+ALT+Escape"

# Switches to the next language of the pack while running. The choice is remembered. "" turns it
# off.
language_trigger = "CTRL+ALT+L"

# A status icon with a language menu and Quit. GNOME shows it only with the AppIndicator extension.
tray = true

# Presses shorter than this many milliseconds are ignored.
min_hold_ms = 300

# The longest single recording, in seconds.
max_seconds = 120

# Pause between setting the clipboard and pasting, in milliseconds.
paste_delay_ms = 100

# Desktop notifications for readiness and errors.
notifications = true

# When speech is recognised. "on-release" recognises the whole recording after you let go. "live"
# (experimental) recognises while you speak, so a long dictation is ready almost at once when you let
# go; the text is still inserted after you let go, not while you hold the shortcut. It uses several
# times more CPU while you speak. The tray menu switches between the two.
decoding = "on-release"

# With decoding = "live": show the words that are not final yet in the tray tooltip. Desktops that
# draw tray tooltips (KDE) show them; GNOME does not, so nothing appears there.
partial_text = true
"#;

/// The settings file `setup` writes for `pack`: [`DEFAULT_FILE`] with that pack named in it.
pub fn default_file_for(pack: &Pack) -> String {
    DEFAULT_FILE
        .replace("pack = \"hi-mr-ur\"", &format!("pack = \"{}\"", pack.id))
        .replace(
            "# language = \"hi\"",
            &format!("# language = \"{}\"", pack.default_language()),
        )
}

/// What the command line may override: the pack and the language. Both win over the settings file.
#[derive(Debug, Default, Clone, Copy)]
pub struct Overrides<'a> {
    pub pack: Option<&'a str>,
    pub language: Option<&'a str>,
}

pub fn config_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("VANUKU_DICTATE_CONFIG").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    dirs::config_dir()
        .map(|d| d.join("vanuku-dictate").join("config.toml"))
        .ok_or_else(|| Error::Config("no configuration directory is available".into()))
}

impl Config {
    /// Load the file, or the defaults when it does not exist.
    pub fn load(path: &Path) -> Result<Self> {
        let config = match std::fs::read_to_string(path) {
            Ok(text) => {
                Self::parse(&text).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => return Err(Error::io(format!("reading {}", path.display()), e)),
        };
        Ok(config)
    }

    pub fn parse(text: &str) -> std::result::Result<Self, String> {
        let config: Config = toml::from_str(text).map_err(|e| e.to_string())?;
        config.validate()?;
        Ok(config)
    }

    /// The code of the language to use in `pack`: the one set, or the pack's first.
    pub fn language_code(&self, pack: &Pack) -> Option<&'static str> {
        if self.language.trim().is_empty() {
            Some(pack.default_language())
        } else {
            pack.language_code(&self.language)
        }
    }

    /// Apply what the command line says. Precedence: command line, then settings file, then the
    /// built-in default. A pack named on the command line brings its own first language unless
    /// the settings' language also exists in it, so `--pack en-fa` works for someone whose
    /// settings say `language = "mr"`. A language named on the command line must exist in the
    /// pack, or this says which ones do.
    pub fn with_overrides(mut self, o: Overrides<'_>) -> Result<Self> {
        if let Some(id) = o.pack {
            let pack = catalog::find(id).ok_or_else(|| unknown_pack(id))?;
            if self.pack != pack.id {
                self.pack = pack.id.to_owned();
                if self.language_code(pack).is_none() {
                    self.language.clear();
                }
            }
        }
        if let Some(language) = o.language {
            language.clone_into(&mut self.language);
        }
        self.validate()
            .map_err(|e| Error::Config(format!("command line: {e}")))?;
        Ok(self)
    }

    pub fn validate(&self) -> std::result::Result<(), String> {
        let pack = catalog::find(&self.pack).ok_or_else(|| unknown_pack(&self.pack).to_string())?;
        if self.language_code(pack).is_none() {
            return Err(format!(
                "language `{}` is not in pack `{}` (it has: {})",
                self.language,
                pack.id,
                pack.language_codes()
            ));
        }
        if self.trigger.trim().is_empty() {
            return Err("`trigger` must not be empty".into());
        }
        let all = [
            ("trigger", &self.trigger),
            ("terminal_trigger", &self.terminal_trigger),
            ("cancel_trigger", &self.cancel_trigger),
            ("language_trigger", &self.language_trigger),
        ];
        for (n, (name, a)) in all.iter().enumerate() {
            for (other, b) in &all[n + 1..] {
                if !a.trim().is_empty() && a.trim().eq_ignore_ascii_case(b.trim()) {
                    return Err(format!("`{name}` and `{other}` must differ"));
                }
            }
        }
        if self.min_hold_ms > 5_000 {
            return Err("`min_hold_ms` must be at most 5000".into());
        }
        if !(1..=600).contains(&self.max_seconds) {
            return Err("`max_seconds` must be between 1 and 600".into());
        }
        if self.paste_delay_ms > 2_000 {
            return Err("`paste_delay_ms` must be at most 2000".into());
        }
        Ok(())
    }
}

fn unknown_pack(id: &str) -> Error {
    Error::UnknownPack(id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_default_file_parses_to_the_defaults() {
        assert_eq!(Config::parse(DEFAULT_FILE).unwrap(), Config::default());
    }

    #[test]
    fn an_empty_file_is_all_defaults() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
    }

    #[test]
    fn keys_override_defaults() {
        let c = Config::parse("language = \"mr\"\npaste = \"ctrl+shift+v\"\nmin_hold_ms = 150")
            .unwrap();
        assert_eq!(
            (c.language.as_str(), c.paste, c.min_hold_ms),
            ("mr", PasteKey::CtrlShiftV, 150)
        );
    }

    #[test]
    fn mistakes_are_reported_not_ignored() {
        for bad in [
            "languge = \"hi\"",
            "language = \"en\"",
            "pack = \"nope\"",
            "paste = \"alt+v\"",
            "max_seconds = 0",
            "max_seconds = 9999",
            "min_hold_ms = 60000",
            "trigger = \"\"",
            "terminal_trigger = \"ctrl+alt+SPACE\"\ntrigger = \"CTRL+ALT+space\"",
            "cancel_trigger = \"CTRL+ALT+L\"",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn live_decoding_is_opt_in() {
        assert_eq!(Config::default().decoding, Decoding::OnRelease);
        assert!(Config::default().partial_text);
        let c = Config::parse("decoding = \"live\"\npartial_text = false").unwrap();
        assert_eq!(c.decoding, Decoding::Live);
        assert!(!c.partial_text);
        assert!(Config::parse("decoding = \"streaming\"").is_err());
    }

    #[test]
    fn the_terminal_shortcut_and_clipboard_restore_can_be_changed() {
        let c = Config::parse("terminal_trigger = \"\"\nrestore_clipboard = false").unwrap();
        assert!(c.terminal_trigger.is_empty() && !c.restore_clipboard);
        let d = Config::default();
        assert!(!d.terminal_trigger.is_empty() && d.restore_clipboard);
    }

    #[test]
    fn a_language_may_be_left_out_and_then_is_the_first_of_the_pack() {
        let c = Config::parse("pack = \"en-fa\"").unwrap();
        let pack = catalog::find("en-fa").unwrap();
        assert_eq!(c.language_code(pack), Some("en"));
        let c = Config::parse("pack = \"en-fa\"\nlanguage = \"Persian\"").unwrap();
        assert_eq!(c.language_code(pack), Some("fa"));
        assert_eq!(
            Config::default().language_code(catalog::find("hi-mr-ur").unwrap()),
            Some("hi")
        );
    }

    #[test]
    fn the_language_must_belong_to_the_pack_and_the_error_lists_the_choices() {
        let err = Config::parse("pack = \"en-fa\"\nlanguage = \"hi\"").unwrap_err();
        assert!(
            err.contains("`hi`") && err.contains("en-fa") && err.contains("en, fa"),
            "{err}"
        );
        assert!(Config::parse("pack = \"hi-mr-ur\"\nlanguage = \"en\"").is_err());
        let err = Config::parse("pack = \"klingon\"").unwrap_err();
        assert!(err.contains("klingon") && err.contains("models"), "{err}");
    }

    #[test]
    fn the_command_line_wins_over_the_settings() {
        let saved = Config::parse("language = \"mr\"").unwrap();

        // A language alone stays in the settings' pack.
        let c = saved
            .clone()
            .with_overrides(Overrides {
                pack: None,
                language: Some("ur"),
            })
            .unwrap();
        assert_eq!((c.pack.as_str(), c.language.as_str()), ("hi-mr-ur", "ur"));

        // A pack alone brings its first language when the settings' one does not exist in it.
        let c = saved
            .clone()
            .with_overrides(Overrides {
                pack: Some("en-ru-uk"),
                language: None,
            })
            .unwrap();
        assert_eq!(c.pack, "en-ru-uk");
        assert_eq!(
            c.language_code(catalog::find("en-ru-uk").unwrap()),
            Some("en")
        );

        // Both together, and a language that does not fit is refused with the choices.
        let c = saved
            .clone()
            .with_overrides(Overrides {
                pack: Some("en-ru-uk"),
                language: Some("Ukrainian"),
            })
            .unwrap();
        assert_eq!(
            c.language_code(catalog::find("en-ru-uk").unwrap()),
            Some("uk")
        );
        let err = saved
            .clone()
            .with_overrides(Overrides {
                pack: Some("en-km"),
                language: Some("mr"),
            })
            .unwrap_err()
            .to_string();
        assert!(err.contains("en, km"), "{err}");
        assert!(
            saved
                .with_overrides(Overrides {
                    pack: Some("nope"),
                    language: None,
                })
                .is_err()
        );
    }

    #[test]
    fn a_language_the_new_pack_shares_is_kept() {
        let saved = Config::parse("pack = \"en-fa\"\nlanguage = \"en\"").unwrap();
        let c = saved
            .with_overrides(Overrides {
                pack: Some("en-km"),
                language: None,
            })
            .unwrap();
        assert_eq!((c.pack.as_str(), c.language.as_str()), ("en-km", "en"));
    }

    #[test]
    fn setup_writes_a_settings_file_for_the_chosen_pack() {
        for pack in catalog::PACKS {
            let c = Config::parse(&default_file_for(pack)).unwrap();
            assert_eq!(c.pack, pack.id);
            assert_eq!(c.language_code(pack), Some(pack.default_language()));
        }
        assert_eq!(
            default_file_for(catalog::find("hi-mr-ur").unwrap()),
            DEFAULT_FILE
        );
    }

    #[test]
    fn a_missing_file_gives_defaults() {
        let c = Config::load(Path::new("/nonexistent/vanuku-dictate/config.toml")).unwrap();
        assert_eq!(c, Config::default());
    }

    #[test]
    fn a_broken_file_names_itself() {
        let dir = std::env::temp_dir().join(format!("vanuku-dictate-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "language = \"zz\"").unwrap();
        let err = Config::load(&file).unwrap_err().to_string();
        assert!(err.contains("config.toml") && err.contains("zz"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
