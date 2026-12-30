//! One daemon at a time. Two would both grab the shortcuts and paste every dictation twice, which
//! is easy to trigger when a launcher icon is clicked while the autostarted copy is already running.
//!
//! The lock is an advisory file lock, so the system releases it when the process dies for any reason;
//! there is no stale lock to clean up. The file also holds the process id, for `stop` and `doctor`.

use crate::error::{Error, Result};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{Read, Seek, Write};
use std::path::PathBuf;

/// Held for as long as the daemon runs.
pub struct Guard {
    _file: File,
}

fn lock_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(dirs::cache_dir)
        .unwrap_or_else(std::env::temp_dir)
        .join("swaraq-lite.lock")
}

fn open() -> Result<File> {
    let path = lock_path();
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| Error::io(format!("opening {}", path.display()), e))
}

fn pid_in(file: &mut File) -> Option<u32> {
    let mut text = String::new();
    file.rewind().ok()?;
    file.read_to_string(&mut text).ok()?;
    text.trim().parse().ok()
}

/// Take the lock, or fail saying who has it.
pub fn acquire() -> Result<Guard> {
    let mut file = open()?;
    match file.try_lock() {
        Ok(()) => {
            let written = file
                .set_len(0)
                .and_then(|()| file.rewind())
                .and_then(|()| write!(file, "{}", std::process::id()))
                .and_then(|()| file.flush());
            if let Err(e) = written {
                log::warn!("could not record the process id: {e}");
            }
            Ok(Guard { _file: file })
        }
        Err(TryLockError::WouldBlock) => {
            let who = pid_in(&mut file).map_or(String::new(), |p| format!(" (process {p})"));
            Err(Error::Other(format!(
                "Swaraq Lite is already running{who}; `swaraq-lite stop` ends it"
            )))
        }
        Err(TryLockError::Error(e)) => Err(Error::io("locking the single-instance file", e)),
    }
}

/// The process id of the running daemon, if there is one.
pub fn running_pid() -> Option<u32> {
    let mut file = open().ok()?;
    match file.try_lock() {
        // Nobody holds it; it is released again when `file` is dropped.
        Ok(()) => None,
        Err(TryLockError::WouldBlock) => pid_in(&mut file),
        Err(TryLockError::Error(_)) => None,
    }
}

/// Ask the running daemon to end.
pub fn stop() -> Result<u32> {
    let pid = running_pid().ok_or_else(|| Error::Other("Swaraq Lite is not running".into()))?;
    let status = std::process::Command::new("kill")
        .arg(pid.to_string())
        .status()
        .map_err(|e| Error::io("running `kill`", e))?;
    if status.success() {
        Ok(pid)
    } else {
        Err(Error::Other(format!("could not stop process {pid}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_instance_is_refused_while_the_first_lives() {
        // A private runtime directory, so this never touches a real daemon.
        let dir = std::env::temp_dir().join(format!("swaraq-lite-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // SAFETY: only this test changes the variable, and no other test reads it.
        unsafe { std::env::set_var("XDG_RUNTIME_DIR", &dir) };

        assert_eq!(running_pid(), None);
        let first = acquire().unwrap();
        assert_eq!(running_pid(), Some(std::process::id()));
        let refused = acquire().err().map(|e| e.to_string()).unwrap_or_default();
        assert!(refused.contains("already running"), "{refused}");
        drop(first);
        assert_eq!(running_pid(), None);
        assert!(acquire().is_ok());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
