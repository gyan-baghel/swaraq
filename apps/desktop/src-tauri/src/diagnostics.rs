//! Opt-in development measurements. Never accepts transcript or error contents.
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::OnceLock;
use std::time::Instant;

static ENABLED: OnceLock<bool> = OnceLock::new();
static EVENTS: AtomicU64 = AtomicU64::new(0);

fn configured(debug: bool, value: Option<&str>) -> bool {
    debug && value == Some("1")
}

pub fn enabled() -> bool {
    *ENABLED.get_or_init(|| {
        configured(
            cfg!(debug_assertions),
            std::env::var("SWARAQ_DIAGNOSTICS").ok().as_deref(),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::configured;

    #[test]
    fn requires_debug_build_and_explicit_opt_in() {
        assert!(configured(true, Some("1")));
        assert!(!configured(false, Some("1")));
        for value in [None, Some("0"), Some("true"), Some("")] {
            assert!(!configured(true, value));
        }
    }
}

pub fn hud_event() {
    if enabled() {
        EVENTS.fetch_add(1, Ordering::Relaxed);
    }
}

/// RAII captures early errors too; call finish only after successful completion.
pub struct Measurement {
    metric: &'static str,
    start: Option<Instant>,
    ok: bool,
}

impl Measurement {
    pub fn start(metric: &'static str) -> Self {
        Self {
            metric,
            start: enabled().then(Instant::now),
            ok: false,
        }
    }

    pub fn finish(mut self) {
        self.ok = true;
    }
}

impl Drop for Measurement {
    fn drop(&mut self) {
        if let Some(start) = self.start {
            eprintln!(
                "swaraq-diagnostics {}",
                serde_json::json!({
                    "metric": self.metric,
                    "elapsedMs": start.elapsed().as_secs_f64() * 1000.0,
                    "ok": self.ok,
                    "hudEventsTotal": EVENTS.load(Ordering::Relaxed),
                })
            );
        }
    }
}
