//! Turns the desktop's shortcut signals into one clean "held" gesture.
//!
//! What GNOME's GlobalShortcuts portal actually sends (measured in the M2 spike):
//!
//! * `Activated` repeats about 25 to 30 times a second while the key is held, following the
//!   keyboard's auto-repeat. Only the first one starts a dictation.
//! * `Deactivated` arrives within a few milliseconds of release, **except** when a chord's modifiers
//!   are released before its main key: then it never arrives, but the repeats stop.
//!
//! So a release is either a `Deactivated`, or a silence in the repeats longer than the keyboard's
//! repeat delay. This type is pure logic with the clock passed in, so every case is unit-tested.

use std::time::{Duration, Instant};

/// A press this soon after a release is a stale repeat, not a new press.
const REARM_GUARD: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Nothing,
    /// The key went down: start recording.
    Start,
    /// The key came up after being held for `held`: stop recording.
    Stop {
        held: Duration,
    },
}

#[derive(Debug)]
enum State {
    Idle { released_at: Option<Instant> },
    Held { since: Instant, last_seen: Instant },
}

#[derive(Debug)]
pub struct HoldTracker {
    state: State,
    /// How long without a repeat counts as a release. `None` when the keyboard does not repeat, in
    /// which case only `Deactivated` ends a hold.
    silence: Option<Duration>,
}

impl HoldTracker {
    pub fn new(silence: Option<Duration>) -> Self {
        Self {
            state: State::Idle { released_at: None },
            silence,
        }
    }

    pub fn on_activated(&mut self, now: Instant) -> Action {
        match &mut self.state {
            State::Idle { released_at } => {
                if released_at.is_some_and(|t| now.duration_since(t) < REARM_GUARD) {
                    return Action::Nothing;
                }
                self.state = State::Held {
                    since: now,
                    last_seen: now,
                };
                Action::Start
            }
            State::Held { last_seen, .. } => {
                *last_seen = now;
                Action::Nothing
            }
        }
    }

    pub fn on_deactivated(&mut self, now: Instant) -> Action {
        match self.state {
            State::Held { since, .. } => {
                self.state = State::Idle {
                    released_at: Some(now),
                };
                Action::Stop {
                    held: now.duration_since(since),
                }
            }
            State::Idle { .. } => Action::Nothing,
        }
    }

    /// Call when the clock reaches [`Self::deadline`], or at any time.
    pub fn on_tick(&mut self, now: Instant) -> Action {
        if let (State::Held { since, last_seen }, Some(silence)) = (&self.state, self.silence) {
            if now.duration_since(*last_seen) >= silence {
                // The hold ended when the repeats stopped, not when we noticed.
                let held = last_seen.duration_since(*since);
                let released_at = *last_seen;
                self.state = State::Idle {
                    released_at: Some(released_at),
                };
                return Action::Stop { held };
            }
        }
        Action::Nothing
    }

    /// When the next tick matters, if ever.
    pub fn deadline(&self) -> Option<Instant> {
        match (&self.state, self.silence) {
            (State::Held { last_seen, .. }, Some(silence)) => Some(*last_seen + silence),
            _ => None,
        }
    }

    /// Forget the current hold without reporting a stop, as when the user cancels.
    pub fn reset(&mut self, now: Instant) {
        self.state = State::Idle {
            released_at: Some(now),
        };
    }

    pub fn is_held(&self) -> bool {
        matches!(self.state, State::Held { .. })
    }
}

/// Tells a new press of a shortcut from the repeats of one that is still held, for shortcuts that
/// act once per press (cancel, next language).
///
/// A release normally ends a press, but GNOME can lose it (see above), so a press also ends when
/// nothing has been heard for `silence`.
#[derive(Debug, Default)]
pub struct PressEdge {
    last: Option<Instant>,
    silence: Option<Duration>,
}

impl PressEdge {
    pub fn new(silence: Option<Duration>) -> Self {
        Self {
            last: None,
            silence,
        }
    }

    /// True for the first `Activated` of a press, false for its repeats.
    pub fn activated(&mut self, now: Instant) -> bool {
        let repeat = match (self.last, self.silence) {
            (Some(last), Some(silence)) => now.duration_since(last) < silence,
            (Some(_), None) => true,
            (None, _) => false,
        };
        self.last = Some(now);
        !repeat
    }

    pub fn deactivated(&mut self) {
        self.last = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    fn tracker() -> (HoldTracker, Instant) {
        (HoldTracker::new(Some(ms(750))), Instant::now())
    }

    #[test]
    fn press_and_release() {
        let (mut t, t0) = tracker();
        assert_eq!(t.on_activated(t0), Action::Start);
        assert!(t.is_held());
        assert_eq!(
            t.on_deactivated(t0 + ms(1200)),
            Action::Stop { held: ms(1200) }
        );
        assert!(!t.is_held());
    }

    #[test]
    fn key_repeat_does_not_restart_the_recording() {
        let (mut t, t0) = tracker();
        assert_eq!(t.on_activated(t0), Action::Start);
        for i in 1..40 {
            assert_eq!(t.on_activated(t0 + ms(500 + i * 33)), Action::Nothing);
        }
        assert_eq!(
            t.on_deactivated(t0 + ms(2000)),
            Action::Stop { held: ms(2000) }
        );
    }

    #[test]
    fn a_missing_deactivated_is_noticed_when_the_repeats_stop() {
        // Modifiers released first: Activated repeats, then silence, and no Deactivated ever.
        let (mut t, t0) = tracker();
        t.on_activated(t0);
        t.on_activated(t0 + ms(500));
        t.on_activated(t0 + ms(533));
        t.on_activated(t0 + ms(1500));
        assert_eq!(t.deadline(), Some(t0 + ms(1500) + ms(750)));
        assert_eq!(
            t.on_tick(t0 + ms(2000)),
            Action::Nothing,
            "still inside the silence window"
        );
        assert_eq!(
            t.on_tick(t0 + ms(2250)),
            Action::Stop { held: ms(1500) },
            "held is measured to the last repeat, not to when the silence was noticed"
        );
        assert_eq!(t.deadline(), None);
    }

    #[test]
    fn without_key_repeat_only_deactivated_ends_a_hold() {
        let mut t = HoldTracker::new(None);
        let t0 = Instant::now();
        t.on_activated(t0);
        assert_eq!(t.deadline(), None);
        assert_eq!(t.on_tick(t0 + Duration::from_secs(60)), Action::Nothing);
        assert_eq!(
            t.on_deactivated(t0 + Duration::from_secs(61)),
            Action::Stop {
                held: Duration::from_secs(61)
            }
        );
    }

    #[test]
    fn a_stale_repeat_right_after_release_is_ignored() {
        let (mut t, t0) = tracker();
        t.on_activated(t0);
        t.on_deactivated(t0 + ms(800));
        assert_eq!(t.on_activated(t0 + ms(850)), Action::Nothing);
        assert!(!t.is_held());
        // A genuine new press a moment later works.
        assert_eq!(t.on_activated(t0 + ms(1100)), Action::Start);
    }

    #[test]
    fn deactivated_while_idle_is_harmless() {
        let (mut t, t0) = tracker();
        assert_eq!(t.on_deactivated(t0), Action::Nothing);
        assert_eq!(t.on_tick(t0), Action::Nothing);
    }

    #[test]
    fn a_tap_is_reported_with_its_short_duration() {
        let (mut t, t0) = tracker();
        t.on_activated(t0);
        assert_eq!(t.on_deactivated(t0 + ms(60)), Action::Stop { held: ms(60) });
    }

    #[test]
    fn a_press_acts_once_however_long_it_is_held() {
        let t0 = Instant::now();
        let mut edge = PressEdge::new(Some(ms(750)));
        assert!(edge.activated(t0));
        // The first repeat comes after the keyboard's repeat delay, then every 33 ms.
        assert!(!edge.activated(t0 + ms(500)));
        assert!(!edge.activated(t0 + ms(533)));
        assert!(!edge.activated(t0 + ms(566)));
    }

    #[test]
    fn a_new_press_after_a_release_acts_again() {
        let t0 = Instant::now();
        let mut edge = PressEdge::new(Some(ms(750)));
        assert!(edge.activated(t0));
        edge.deactivated();
        assert!(edge.activated(t0 + ms(100)));
    }

    #[test]
    fn a_lost_release_is_noticed_by_the_silence() {
        let t0 = Instant::now();
        let mut edge = PressEdge::new(Some(ms(750)));
        assert!(edge.activated(t0));
        assert!(!edge.activated(t0 + ms(500)));
        assert!(edge.activated(t0 + ms(2000)));
    }

    #[test]
    fn without_repeat_only_a_release_ends_a_press() {
        let t0 = Instant::now();
        let mut edge = PressEdge::new(None);
        assert!(edge.activated(t0));
        assert!(!edge.activated(t0 + ms(5000)));
        edge.deactivated();
        assert!(edge.activated(t0 + ms(6000)));
    }

    #[test]
    fn reset_forgets_a_hold() {
        let (mut t, t0) = tracker();
        assert_eq!(t.on_activated(t0), Action::Start);
        t.reset(t0 + ms(300));
        assert!(!t.is_held());
        assert_eq!(t.on_tick(t0 + ms(5000)), Action::Nothing);
    }
}
