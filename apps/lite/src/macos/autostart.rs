//! Starting at login: a LaunchAgent in the user's own `~/Library/LaunchAgents`. No administrator
//! rights. macOS runs it at the next login; nothing is started now.

use super::APP_ID;
use crate::error::{Error, Result};
use crate::macos_pure::launch_agent_plist;
use std::path::{Path, PathBuf};

pub fn plist_path() -> Result<PathBuf> {
    let home = dirs::home_dir().ok_or(Error::NoDataDir)?;
    Ok(home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{APP_ID}.plist")))
}

pub fn enabled() -> bool {
    plist_path().is_ok_and(|p| p.is_file())
}

/// Turn the login item on (pointing at `exe`) or off. Turning it off when it was never on is fine.
pub fn set(enable: bool, exe: &Path) -> Result<()> {
    let path = plist_path()?;
    if enable {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| Error::io(format!("creating {}", dir.display()), e))?;
        }
        std::fs::write(&path, launch_agent_plist(APP_ID, exe))
            .map_err(|e| Error::io(format!("writing {}", path.display()), e))
    } else {
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(Error::io(format!("removing {}", path.display()), e)),
        }
    }
}
