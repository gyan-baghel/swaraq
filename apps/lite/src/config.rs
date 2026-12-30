//! The user's settings: `~/.config/swaraq-lite/config.toml`.
//!
//! The file is optional. Every key has a default, and an unknown key is an error rather than being
//! ignored, so a typo cannot silently do nothing. The app never rewrites this file; choices it
//! makes itself belong in a separate state file (docs/Architecture.md).

use crate::asr::catalog;
use crate::error::{Error, Result};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// Which key combination is sent to paste. Terminals want the second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub enum PasteKey {
    #[serde(rename = "ctrl+v")]
    CtrlV,
    #[serde(rename = "ctrl+shift+v")]
    CtrlShiftV,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Language pack to use. See `swaraq-lite models`.
    pub pack: String,
    /// Language inside the pack: `hi`, `mr` or `ur` for the default pack.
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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pack: "hi-mr-ur".into(),
            language: "hi".into(),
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
        }
    }
}

/// The file written by `setup`, so every option is discoverable.
pub const DEFAULT_FILE: &str = r#"# Swaraq Lite settings. Every line is optional; these are the defaults.
# Restart `swaraq-lite run` after changing anything.

# Language pack, and the language inside it (hi, mr or ur for the default pack).
pack = "hi-mr-ur"
language = "hi"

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

# Switches to the next language of the pack (Hindi, Marathi, Urdu) while running. The choice is
# remembered. "" turns it off.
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
"#;

pub fn config_path() -> Result<PathBuf> {
    if let Some(path) = std::env::var_os("SWARAQ_LITE_CONFIG").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    dirs::config_dir()
        .map(|d| d.join("swaraq-lite").join("config.toml"))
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

    pub fn validate(&self) -> std::result::Result<(), String> {
        let pack = catalog::find(&self.pack).ok_or_else(|| {
            let known: Vec<_> = catalog::PACKS.iter().map(|p| p.id).collect();
            format!("unknown pack `{}` (known: {})", self.pack, known.join(", "))
        })?;
        if pack.language_code(&self.language).is_none() {
            let codes: Vec<_> = pack.languages.iter().map(|(_, c)| *c).collect();
            return Err(format!(
                "language `{}` is not in pack `{}` (it has: {})",
                self.language,
                pack.id,
                codes.join(", ")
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
    fn the_terminal_shortcut_and_clipboard_restore_can_be_changed() {
        let c = Config::parse("terminal_trigger = \"\"\nrestore_clipboard = false").unwrap();
        assert!(c.terminal_trigger.is_empty() && !c.restore_clipboard);
        let d = Config::default();
        assert!(!d.terminal_trigger.is_empty() && d.restore_clipboard);
    }

    #[test]
    fn a_missing_file_gives_defaults() {
        let c = Config::load(Path::new("/nonexistent/swaraq/config.toml")).unwrap();
        assert_eq!(c, Config::default());
    }

    #[test]
    fn a_broken_file_names_itself() {
        let dir = std::env::temp_dir().join(format!("swaraq-lite-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("config.toml");
        std::fs::write(&file, "language = \"zz\"").unwrap();
        let err = Config::load(&file).unwrap_err().to_string();
        assert!(err.contains("config.toml") && err.contains("zz"), "{err}");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
