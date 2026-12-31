//! The files a desktop app leaves behind: its desktop entry and, if asked, an autostart entry.
//!
//! The desktop entry is not decoration. The portal identifies a host app by an id that must match an
//! installed `<id>.desktop`; without it every portal call fails ("App info not found").
//!
//! Three ways of being installed change what this module does:
//!
//! - **Built or unpacked by hand** (tarball, `cargo install`): we write the entry ourselves, pointing at
//!   the running binary.
//! - **AppImage**: the binary runs from a mount that disappears when the app quits, so the entry must
//!   point at the `.AppImage` file itself (`$APPIMAGE`), never at `current_exe()`.
//! - **A system package or a Flatpak** brings its own entry (`/usr/share/applications`,
//!   `/app/share/applications`), which the portal finds by itself. We then write nothing.

use super::APP_ID;
use crate::error::{Error, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Whether we are running inside a Flatpak sandbox. The portal then knows the app id already, and
/// registering a host id would be refused.
pub fn in_flatpak() -> bool {
    Path::new("/.flatpak-info").exists() || std::env::var_os("FLATPAK_ID").is_some()
}

fn user_entry_path() -> Result<PathBuf> {
    let base = dirs::data_dir().ok_or(Error::NoDataDir)?;
    Ok(base.join("applications").join(format!("{APP_ID}.desktop")))
}

/// The desktop entry that a package put in a system-wide data directory, if there is one.
fn system_entry() -> Option<PathBuf> {
    let dirs = std::env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
    std::env::split_paths(&dirs)
        .map(|d| d.join("applications").join(format!("{APP_ID}.desktop")))
        .find(|p| p.is_file())
}

/// The entry the desktop will use: ours if we wrote one, otherwise the package's.
pub fn entry_path() -> Result<PathBuf> {
    let user = user_entry_path()?;
    Ok(if user.is_file() {
        user
    } else {
        system_entry().unwrap_or(user)
    })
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

/// The app's own icon when one is installed (the tarball and the packages ship it), else a stock one.
fn icon_name() -> &'static str {
    let file = format!("icons/hicolor/scalable/apps/{APP_ID}.svg");
    let user = dirs::data_dir().map(|d| d.join(&file));
    let system = std::env::var_os("XDG_DATA_DIRS")
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| OsString::from("/usr/local/share:/usr/share"));
    let installed = user.is_some_and(|p| p.is_file())
        || std::env::split_paths(&system).any(|d| d.join(&file).is_file());
    if installed {
        APP_ID
    } else {
        "audio-input-microphone"
    }
}

pub fn entry_text(exe: &Path, autostart: bool) -> String {
    let mut text = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Vanuku Dictate\n\
         Comment=Offline dictation for Hindi, Marathi and Urdu\n\
         Exec={} run\n\
         Icon={}\n\
         Terminal=false\n\
         Categories=Utility;Accessibility;\n\
         StartupNotify=false\n",
        quote_exec(exe),
        icon_name()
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

/// What the desktop entry must launch: the `.AppImage` file when we run from one, else this binary.
fn launch_target_for(appimage: Option<OsString>, exe: PathBuf) -> PathBuf {
    match appimage.map(PathBuf::from) {
        Some(file) if file.is_absolute() && file.is_file() => file,
        _ => exe,
    }
}

fn launch_target() -> Result<PathBuf> {
    let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
    Ok(launch_target_for(std::env::var_os("APPIMAGE"), exe))
}

/// Install the desktop entry for the running binary, unless a package already provides one.
pub fn install_entry() -> Result<PathBuf> {
    let path = user_entry_path()?;
    if !path.is_file()
        && let Some(provided) = system_entry()
    {
        return Ok(provided);
    }
    write_if_changed(&path, &entry_text(&launch_target()?, false))?;
    Ok(path)
}

pub fn entry_installed() -> bool {
    entry_path().is_ok_and(|p| p.is_file())
}

/// Start at login, or stop doing so.
///
/// In a Flatpak the host never reads our `autostart` folder, so the Background portal is asked to
/// do it; the file is then kept only as a record for [`autostart_enabled`].
pub fn set_autostart(enabled: bool) -> Result<()> {
    let path = autostart_path()?;
    if in_flatpak() {
        super::portal::set_background_autostart(enabled)?;
    }
    if enabled {
        write_if_changed(&path, &entry_text(&launch_target()?, true))?;
    } else if let Err(e) = std::fs::remove_file(&path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(Error::io(format!("removing {}", path.display()), e));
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
            quote_exec(Path::new("/usr/bin/vanuku-dictate")),
            "\"/usr/bin/vanuku-dictate\""
        );
        assert_eq!(
            quote_exec(Path::new("/home/a b/$x/s\"q")),
            "\"/home/a b/\\$x/s\\\"q\""
        );
    }

    #[test]
    fn the_entry_runs_the_daemon_and_is_named_for_the_app_id() {
        let text = entry_text(Path::new("/opt/vanuku-dictate"), false);
        assert!(text.starts_with("[Desktop Entry]\n"));
        assert!(text.contains("Exec=\"/opt/vanuku-dictate\" run\n"));
        assert!(!text.contains("Autostart"));
        assert!(entry_text(Path::new("/x"), true).contains("X-GNOME-Autostart-enabled=true"));
        assert!(entry_path().unwrap().ends_with(format!("{APP_ID}.desktop")));
    }

    #[test]
    fn an_appimage_is_launched_by_its_file_not_its_mount() {
        let dir =
            std::env::temp_dir().join(format!("vanuku-dictate-appimage-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let image = dir.join("Vanuku-Dictate.AppImage");
        std::fs::write(&image, b"x").unwrap();
        let mount = PathBuf::from("/tmp/.mount_abc/usr/bin/vanuku-dictate");

        let chosen = launch_target_for(Some(image.clone().into()), mount.clone());
        assert_eq!(chosen, image);
        // Not an AppImage, or the variable points at nothing real: use the binary.
        assert_eq!(launch_target_for(None, mount.clone()), mount);
        assert_eq!(
            launch_target_for(Some("/no/such/file.AppImage".into()), mount.clone()),
            mount
        );
        assert_eq!(
            launch_target_for(Some("relative.AppImage".into()), mount.clone()),
            mount
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writing_is_skipped_when_nothing_changed() {
        let dir =
            std::env::temp_dir().join(format!("vanuku-dictate-desktop-{}", std::process::id()));
        let file = dir.join("a").join("x.desktop");
        assert!(write_if_changed(&file, "one").unwrap());
        assert!(!write_if_changed(&file, "one").unwrap());
        assert!(write_if_changed(&file, "two").unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
