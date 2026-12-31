//! A tiny logger: `[  12.345s] INFO message` on stderr. The level comes from `VANUKU_DICTATE_LOG`
//! (`error`, `warn`, `info`, `debug`, `trace`; default `info`). Transcripts are only ever logged at
//! `debug`, so the default log never contains what was dictated.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::fs::File;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::str::FromStr;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

/// A log file bigger than this is started afresh when the program starts.
const MAX_LOG_BYTES: u64 = 1 << 20;

struct Logger {
    started: Instant,
    level: LevelFilter,
}

/// Where lines go when the daemon has no terminal (it was started from a menu or at login). Set at
/// most once, by [`log_to_file_if_headless`].
static FILE: OnceLock<Mutex<File>> = OnceLock::new();

/// Called by the daemon: with no terminal there is nowhere to read the log, so keep it in a file.
/// Other commands keep writing to stderr, so their output can still be piped.
pub fn log_to_file_if_headless() {
    if !std::io::stderr().is_terminal()
        && let Some(file) = open_file()
    {
        let _ = FILE.set(Mutex::new(file));
    }
}

/// The log used when the program has no terminal, e.g. `~/.local/state/vanuku-dictate/vanuku-dictate.log`.
pub fn file_path() -> Option<PathBuf> {
    let base = dirs::state_dir().or_else(dirs::data_local_dir)?;
    Some(base.join("vanuku-dictate").join("vanuku-dictate.log"))
}

fn open_file() -> Option<File> {
    let path = file_path()?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_LOG_BYTES);
    std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(!too_big)
        .truncate(too_big)
        .open(path)
        .ok()
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &Record<'_>) {
        if self.enabled(record.metadata()) {
            let level = match record.level() {
                Level::Error => "ERROR",
                Level::Warn => "WARN ",
                Level::Info => "INFO ",
                Level::Debug => "DEBUG",
                Level::Trace => "TRACE",
            };
            let line = format!(
                "[{:>8.3}s] {level} {}",
                self.started.elapsed().as_secs_f64(),
                record.args()
            );
            match FILE.get() {
                Some(file) => {
                    if let Ok(mut file) = file.lock() {
                        let _ = writeln!(file, "{line}");
                    }
                }
                None => eprintln!("{line}"),
            }
        }
    }

    fn flush(&self) {}
}

pub fn init() {
    let level = std::env::var("VANUKU_DICTATE_LOG")
        .ok()
        .and_then(|v| LevelFilter::from_str(&v).ok())
        .unwrap_or(LevelFilter::Info);
    // One logger for the life of the process, so leaking it is the intended lifetime.
    let logger: &'static Logger = Box::leak(Box::new(Logger {
        started: Instant::now(),
        level,
    }));
    if log::set_logger(logger).is_ok() {
        log::set_max_level(level);
    }
}
