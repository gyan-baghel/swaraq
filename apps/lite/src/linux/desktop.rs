//! The files a desktop app leaves behind: its desktop entry and, if asked, an autostart entry.
//!
//! The desktop entry is not decoration. The portal identifies a host app by an id that must match an
//! installed `<id>.desktop`; without it every portal call fails ("App info not found").

use super::APP_ID;
use crate::error::{Error, Result};
use std::path::{Path, PathBuf};

pub fn entry_path() -> Result<PathBuf> {
    let base = dirs::data_dir().ok_or(Error::NoDataDir)?;
    Ok(base.join("applications").join(format!("{APP_ID}.desktop")))
}

pub fn autostart_path() -> Result<PathBuf> {
    let base = dirs::config_dir().ok_or(Error::NoDataDir)?;
    Ok(base.join("autostart").join(format!("{APP_ID}.desktop")))
}

/// Quote a path for the `Exec` key (Desktop Entry Specification, "The Exec key").
fn quote_exec(path: &Path) -> String {
    let mut out = String::from("\"");
    for c in path.to_string_lossy().chars() {
        if matches!(c, '"' | '`' | '$' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

pub fn entry_text(exe: &Path, autostart: bool) -> String {
    let mut text = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Swaraq Lite\n\
         Comment=Offline dictation for Hindi, Marathi and Urdu\n\
         Exec={} run\n\
         Icon=audio-input-microphone\n\
         Terminal=false\n\
         Categories=Utility;Accessibility;\n\
         StartupNotify=false\n",
        quote_exec(exe)
    );
    if autostart {
        text.push_str("X-GNOME-Autostart-enabled=true\n");
    }
    text
}

/// Write `text` to `path` unless it is already there. Returns whether anything changed.
fn write_if_changed(path: &Path, text: &str) -> Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|e| Error::io(format!("creating {}", parent.display()), e))?;
    }
    std::fs::write(path, text).map_err(|e| Error::io(format!("writing {}", path.display()), e))?;
    Ok(true)
}

/// Install the desktop entry for the running binary.
pub fn install_entry() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
    let path = entry_path()?;
    write_if_changed(&path, &entry_text(&exe, false))?;
    Ok(path)
}

pub fn entry_installed() -> bool {
    entry_path().is_ok_and(|p| p.is_file())
}

/// Start at login, or stop doing so.
pub fn set_autostart(enabled: bool) -> Result<()> {
    let path = autostart_path()?;
    if enabled {
        let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
        write_if_changed(&path, &entry_text(&exe, true))?;
    } else if let Err(e) = std::fs::remove_file(&path) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(Error::io(format!("removing {}", path.display()), e));
        }
    }
    Ok(())
}

pub fn autostart_enabled() -> bool {
    autostart_path().is_ok_and(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_paths_are_quoted_and_escaped() {
        assert_eq!(
            quote_exec(Path::new("/usr/bin/swaraq-lite")),
            "\"/usr/bin/swaraq-lite\""
        );
        assert_eq!(
            quote_exec(Path::new("/home/a b/$x/s\"q")),
            "\"/home/a b/\\$x/s\\\"q\""
        );
    }

    #[test]
    fn the_entry_runs_the_daemon_and_is_named_for_the_app_id() {
        let text = entry_text(Path::new("/opt/swaraq-lite"), false);
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("Exec=\"/opt/swaraq-lite\" run\n"));
        assert!(!text.contains("Autostart"));
        assert!(entry_text(Path::new("/x"), true).contains("X-GNOME-Autostart-enabled=true"));
        assert!(entry_path().unwrap().ends_with(format!("{APP_ID}.desktop")));
    }

    #[test]
    fn writing_is_skipped_when_nothing_changed() {
        let dir = std::env::temp_dir().join(format!("swaraq-lite-desktop-{}", std::process::id()));
        let file = dir.join("a").join("x.desktop");
        assert!(write_if_changed(&file, "one").unwrap());
        assert!(!write_if_changed(&file, "one").unwrap());
        assert!(write_if_changed(&file, "two").unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
