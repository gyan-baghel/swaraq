//! A tiny logger: `[  12.345s] INFO message` on stderr. The level comes from `SWARAQ_LOG`
//! (`error`, `warn`, `info`, `debug`, `trace`; default `info`). Transcripts are only ever logged at
//! `debug`, so the default log never contains what was dictated.

use log::{Level, LevelFilter, Log, Metadata, Record};
use std::str::FromStr;
use std::time::Instant;

struct Logger {
    started: Instant,
    level: LevelFilter,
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
            eprintln!(
                "[{:>8.3}s] {level} {}",
                self.started.elapsed().as_secs_f64(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

pub fn init() {
    let level = std::env::var("SWARAQ_LOG")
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
