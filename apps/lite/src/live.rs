//! Live dictation: text is inserted sentence by sentence while the user is still speaking.
//!
//! This module is the part that decides what happens to each event a live recognition produces. It
//! knows nothing about microphones, models or desktops: the recogniser and the place the text goes
//! are traits, so the rules can be tested with scripted fakes.
//!
//! The rules (docs/Live-mode-plan.md):
//!
//! * a finished sentence (`Commit`) is handed to the sink once, in order, and never changes;
//! * provisional text (`Partial`) is shown, never inserted;
//! * once the user cancels, nothing more is handed over or shown;
//! * a recognition that is dropped without `Finish` (a cancel, or a press too short to count) ends
//!   without flushing the open sentence.
//!
//! Whether a sentence is typed at once or held until the key is released is the sink's decision.
//! The daemon's sink holds them: typing while the user still holds the shortcut's modifiers makes
//! the desktop see those keys released, which ends the hold in the middle of a sentence.

use crate::asr::engine::{LiveEvent, Recognizer};
use std::sync::mpsc::Receiver;

/// What the main thread sends to the worker while a dictation is going on.
#[derive(Debug)]
pub enum Feed {
    /// 16 kHz mono audio, as it was recorded.
    Audio(Vec<f32>),
    /// The key was released: the audio has ended.
    Finish,
}

/// Where a live dictation's text goes.
pub trait Sink {
    /// A finished piece. Called in order.
    fn commit(&mut self, text: &str);
    /// The key was released; the audio has ended and the last sentence is being recognised.
    fn released(&mut self);
    /// The provisional text to show now. An empty string clears it.
    fn partial(&mut self, text: &str);
    /// Called exactly once when the dictation is over, however it ended, so that whatever the sink
    /// borrowed (the clipboard) can be given back. `keep` is false when the dictation was
    /// cancelled or dropped, and then nothing that was held back may be inserted.
    fn end(&mut self, keep: bool);
}

/// How a live dictation ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// The audio ended and everything was flushed.
    Finished,
    /// Cancelled, or dropped before it finished. Nothing more was inserted.
    Aborted,
    /// The recogniser failed. What was inserted before stays.
    Failed(String),
}

/// Run one live dictation to its end. `feed` carries the audio; `cancelled` says whether the user
/// cancelled meanwhile.
pub fn run(
    recognizer: &mut dyn Recognizer,
    feed: &Receiver<Feed>,
    sink: &mut dyn Sink,
    cancelled: &dyn Fn() -> bool,
) -> Ended {
    let mut shown = String::new();
    let ended = drive(recognizer, feed, sink, cancelled, &mut shown);
    if !shown.is_empty() {
        sink.partial("");
    }
    sink.end(ended != Ended::Aborted);
    ended
}

fn drive(
    recognizer: &mut dyn Recognizer,
    feed: &Receiver<Feed>,
    sink: &mut dyn Sink,
    cancelled: &dyn Fn() -> bool,
    shown: &mut String,
) -> Ended {
    loop {
        // The sender going away without `Finish` means the dictation was dropped.
        let Ok(message) = feed.recv() else {
            return Ended::Aborted;
        };
        if cancelled() {
            return Ended::Aborted;
        }
        let (events, last) = match message {
            Feed::Audio(samples) => match recognizer.push(&samples) {
                Ok(events) => (events, false),
                Err(e) => return Ended::Failed(e.to_string()),
            },
            Feed::Finish => {
                sink.released();
                (recognizer.finish(), true)
            }
        };
        for event in events {
            if cancelled() {
                return Ended::Aborted;
            }
            match event {
                LiveEvent::Commit(text) => {
                    sink.commit(&text);
                    // What was on show is now either inserted or stale.
                    if !shown.is_empty() {
                        shown.clear();
                        sink.partial("");
                    }
                }
                LiveEvent::Partial(text) => {
                    if text != *shown {
                        sink.partial(&text);
                        *shown = text;
                    }
                }
            }
        }
        if last {
            return Ended::Finished;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::error::{Error, Result};
    use std::cell::Cell;
    use std::collections::VecDeque;
    use std::sync::mpsc;

    /// Answers each `push` with the next scripted batch of events, and `finish` with the last.
    struct Script {
        pushes: VecDeque<Vec<LiveEvent>>,
        at_finish: Vec<LiveEvent>,
        fail_on_push: Option<usize>,
        pushed: usize,
        finished: bool,
    }

    impl Script {
        fn new(pushes: Vec<Vec<LiveEvent>>, at_finish: Vec<LiveEvent>) -> Self {
            Self {
                pushes: pushes.into(),
                at_finish,
                fail_on_push: None,
                pushed: 0,
                finished: false,
            }
        }
    }

    impl Recognizer for Script {
        fn push(&mut self, _samples: &[f32]) -> Result<Vec<LiveEvent>> {
            self.pushed += 1;
            if self.fail_on_push == Some(self.pushed) {
                return Err(Error::Recognition("scripted failure".into()));
            }
            Ok(self.pushes.pop_front().unwrap_or_default())
        }

        fn finish(&mut self) -> Vec<LiveEvent> {
            self.finished = true;
            std::mem::take(&mut self.at_finish)
        }
    }

    #[derive(Default)]
    struct Record {
        commits: Vec<String>,
        shown: Vec<String>,
        ended: Vec<bool>,
        released: usize,
    }

    impl Sink for Record {
        fn commit(&mut self, text: &str) {
            self.commits.push(text.to_owned());
        }
        fn partial(&mut self, text: &str) {
            self.shown.push(text.to_owned());
        }
        fn released(&mut self) {
            self.released += 1;
        }
        fn end(&mut self, keep: bool) {
            self.ended.push(keep);
        }
    }

    fn commit(text: &str) -> LiveEvent {
        LiveEvent::Commit(text.into())
    }
    fn partial(text: &str) -> LiveEvent {
        LiveEvent::Partial(text.into())
    }

    /// Send `messages`, then end the dictation as the key release would (`finish`) or as a drop would.
    fn feed_of(chunks: usize, finish: bool) -> Receiver<Feed> {
        let (tx, rx) = mpsc::channel();
        for _ in 0..chunks {
            tx.send(Feed::Audio(vec![0.0; 1600])).unwrap();
        }
        if finish {
            tx.send(Feed::Finish).unwrap();
        }
        rx
    }

    #[test]
    fn sentences_are_inserted_in_order_and_once() {
        let mut script = Script::new(
            vec![
                vec![partial("एक")],
                vec![commit("एक दो."), partial("तीन")],
                vec![],
                vec![commit(" तीन चार.")],
            ],
            vec![commit(" पाँच.")],
        );
        let mut sink = Record::default();
        let ended = run(&mut script, &feed_of(4, true), &mut sink, &|| false);
        assert_eq!(ended, Ended::Finished);
        assert_eq!(sink.commits, ["एक दो.", " तीन चार.", " पाँच."]);
        assert!(script.finished);
        assert_eq!(sink.ended, [true]);
        assert_eq!(sink.released, 1);
    }

    #[test]
    fn partial_text_is_shown_but_never_inserted() {
        let mut script = Script::new(vec![vec![partial("a")], vec![partial("ab")]], vec![]);
        let mut sink = Record::default();
        run(&mut script, &feed_of(2, true), &mut sink, &|| false);
        assert!(sink.commits.is_empty());
        // Shown as it changed, then cleared when the dictation ended.
        assert_eq!(sink.shown, ["a", "ab", ""]);
    }

    #[test]
    fn an_unchanged_partial_is_not_shown_again() {
        let mut script = Script::new(vec![vec![partial("a")], vec![partial("a")]], vec![]);
        let mut sink = Record::default();
        run(&mut script, &feed_of(2, true), &mut sink, &|| false);
        assert_eq!(sink.shown, ["a", ""]);
    }

    #[test]
    fn a_commit_clears_what_was_on_show() {
        let mut script = Script::new(
            vec![vec![partial("a")], vec![commit("a."), partial("b")]],
            vec![],
        );
        let mut sink = Record::default();
        run(&mut script, &feed_of(2, true), &mut sink, &|| false);
        assert_eq!(sink.shown, ["a", "", "b", ""]);
        assert_eq!(sink.commits, ["a."]);
    }

    #[test]
    fn cancelling_inserts_nothing_more() {
        let mut script = Script::new(
            vec![vec![commit("एक.")], vec![commit(" दो.")]],
            vec![commit(" तीन.")],
        );
        let mut sink = Record::default();
        // The user cancels after the first sentence went in.
        let calls = Cell::new(0);
        let cancelled = || {
            calls.set(calls.get() + 1);
            calls.get() > 3
        };
        let ended = run(&mut script, &feed_of(2, true), &mut sink, &cancelled);
        assert_eq!(ended, Ended::Aborted);
        assert_eq!(sink.commits, ["एक."]);
        assert!(!script.finished, "the open sentence must not be flushed");
        assert_eq!(sink.ended, [false], "held sentences must be discarded");
    }

    #[test]
    fn cancelling_before_any_audio_does_nothing() {
        let mut script = Script::new(vec![vec![commit("x.")]], vec![commit("y.")]);
        let mut sink = Record::default();
        let ended = run(&mut script, &feed_of(1, true), &mut sink, &|| true);
        assert_eq!(ended, Ended::Aborted);
        assert!(sink.commits.is_empty());
        assert_eq!(script.pushed, 0);
        assert_eq!(sink.ended.len(), 1);
    }

    #[test]
    fn a_dropped_dictation_is_aborted_without_flushing() {
        let mut script = Script::new(vec![vec![partial("a")]], vec![commit("never.")]);
        let mut sink = Record::default();
        // No `Finish`: the sender is dropped, as for a press too short to count.
        let ended = run(&mut script, &feed_of(1, false), &mut sink, &|| false);
        assert_eq!(ended, Ended::Aborted);
        assert!(sink.commits.is_empty());
        assert!(!script.finished);
        assert_eq!(sink.shown, ["a", ""]);
        assert_eq!(sink.ended, [false]);
        assert_eq!(sink.released, 0);
    }

    #[test]
    fn a_recogniser_failure_keeps_what_was_inserted_and_ends_the_sink() {
        let mut script = Script::new(vec![vec![commit("एक.")], vec![commit("never.")]], vec![]);
        script.fail_on_push = Some(2);
        let mut sink = Record::default();
        let ended = run(&mut script, &feed_of(2, true), &mut sink, &|| false);
        assert!(matches!(ended, Ended::Failed(_)));
        assert_eq!(sink.commits, ["एक."]);
        // What was recognised before the failure is still worth inserting.
        assert_eq!(sink.ended, [true]);
    }

    #[test]
    fn silence_inserts_nothing() {
        let mut script = Script::new(vec![vec![], vec![]], vec![]);
        let mut sink = Record::default();
        let ended = run(&mut script, &feed_of(2, true), &mut sink, &|| false);
        assert_eq!(ended, Ended::Finished);
        assert!(sink.commits.is_empty() && sink.shown.is_empty());
        assert_eq!(sink.ended.len(), 1);
    }
}
