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
        .join("vanuku-dictate.lock")
}

fn open() -> Result<File> {
    let path = lock_path();
    // A fresh account may not have the cache directory yet.
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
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
                "Vanuku Dictate is already running{who}; `vanuku-dictate stop` ends it"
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

/// Start the daemon in the background and return at once, so the terminal is free again.
///
/// The daemon is this same program run as `run`, in its own process group and with no terminal
/// attached, so Ctrl+C and closing the window do not reach it. Its log goes to the log file.
pub fn start_detached(options: &[String]) -> Result<u32> {
    use std::os::unix::process::CommandExt;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    if let Some(pid) = running_pid() {
        return Err(Error::Other(format!(
            "Vanuku Dictate is already running (process {pid})"
        )));
    }
    let exe = std::env::current_exe().map_err(|e| Error::io("finding this program", e))?;
    let mut child = std::process::Command::new(exe)
        .arg("run")
        .args(options)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| Error::io("starting the daemon", e))?;
    // Wait until it holds the lock (it is up), or has already given up (it printed why to the log).
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if let Some(pid) = running_pid() {
            return Ok(pid);
        }
        if let Ok(Some(status)) = child.try_wait() {
            return Err(Error::Other(format!(
                "the daemon stopped right away ({status}); see the log file shown by `vanuku-dictate doctor`"
            )));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(Error::Other(
        "the daemon did not start within 5 s; see the log file shown by `vanuku-dictate doctor`"
            .into(),
    ))
}

/// Replace this process with a fresh copy of itself: the same arguments, the same process id, the
/// same log. Returns only if that failed.
///
/// A binary replaced on disk since this one started shows up as `... (deleted)`; the copy that
/// replaced it is the one to run.
pub fn restart() -> Error {
    use std::os::unix::process::CommandExt;

    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(e) => return Error::io("finding this program", e),
    };
    let exe = exe.to_string_lossy();
    let exe = exe.strip_suffix(" (deleted)").unwrap_or(&exe);
    let failed = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .exec();
    Error::io("restarting the daemon", failed)
}

/// Ask the running daemon to end.
pub fn stop() -> Result<u32> {
    let pid = running_pid().ok_or_else(|| Error::Other("Vanuku Dictate is not running".into()))?;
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
        let dir = std::env::temp_dir().join(format!("vanuku-dictate-lock-{}", std::process::id()));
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
