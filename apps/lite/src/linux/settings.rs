//! Desktop settings that change how the hotkey must be read.

use std::process::Command;
use std::time::Duration;

/// The keyboard's auto-repeat, which decides how long a silence means "the key was released".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyRepeat {
    pub enabled: bool,
    /// How long a held key waits before it starts repeating.
    pub delay: Duration,
}

impl Default for KeyRepeat {
    /// GNOME's own defaults.
    fn default() -> Self {
        Self {
            enabled: true,
            delay: Duration::from_millis(500),
        }
    }
}

/// Read GNOME's setting; anywhere it cannot be read, assume the defaults.
pub fn key_repeat() -> KeyRepeat {
    let get = |key: &str| {
        Command::new("gsettings")
            .args(["get", "org.gnome.desktop.peripherals.keyboard", key])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
    };
    let default = KeyRepeat::default();
    KeyRepeat {
        enabled: get("repeat").map_or(default.enabled, |v| v != "false"),
        delay: get("delay")
            .and_then(|v| parse_delay(&v))
            .unwrap_or(default.delay),
    }
}

/// `uint32 500` as printed by `gsettings`.
fn parse_delay(text: &str) -> Option<Duration> {
    let number = text.split_whitespace().last()?;
    number.parse::<u64>().ok().map(Duration::from_millis)
}

/// How long without a repeat counts as a release: the repeat delay plus a margin for the first
/// repeat to arrive. `None` when the keyboard does not repeat.
pub fn release_silence(repeat: KeyRepeat) -> Option<Duration> {
    repeat
        .enabled
        .then(|| repeat.delay + Duration::from_millis(250))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gsettings_output_is_parsed() {
        assert_eq!(parse_delay("uint32 500"), Some(Duration::from_millis(500)));
        assert_eq!(
            parse_delay("uint32 1000\n"),
            Some(Duration::from_millis(1000))
        );
        assert_eq!(parse_delay("nonsense"), None);
        assert_eq!(parse_delay(""), None);
    }

    #[test]
    fn silence_follows_the_repeat_delay() {
        let slow = KeyRepeat {
            enabled: true,
            delay: Duration::from_millis(900),
        };
        assert_eq!(release_silence(slow), Some(Duration::from_millis(1150)));
        let off = KeyRepeat {
            enabled: false,
            delay: Duration::from_millis(500),
        };
        assert_eq!(release_silence(off), None);
        assert_eq!(
            release_silence(KeyRepeat::default()),
            Some(Duration::from_millis(750))
        );
    }
}
