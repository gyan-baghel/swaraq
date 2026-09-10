//! Pure result ledger: useful without Tauri, a decoder, or a target application.
use super::*;
pub fn commit(snapshot: &mut Snapshot, text: &str) {
    if text.is_empty() {
        return;
    }
    let current = snapshot.final_text.get_or_insert_with(String::new);
    if !current.is_empty() {
        current.push(' ');
    }
    current.push_str(text);
    snapshot.partial_text.clear();
}
pub fn remaining(snapshot: &Snapshot) -> Result<String, String> {
    if snapshot.delivery.uncertain {
        return Err("Previous delivery is uncertain; copy text instead".into());
    }
    Ok(snapshot
        .final_text
        .as_deref()
        .unwrap_or("")
        .chars()
        .skip(snapshot.delivery.emitted_chars)
        .collect())
}
pub fn receipt(snapshot: &mut Snapshot, result: delivery::Receipt) {
    snapshot.delivery.active = false;
    snapshot.delivery.emitted_chars += result.emitted;
    snapshot.delivery.uncertain |= result.uncertain;
    snapshot.error = result
        .error
        .map(|e| SessionError::new("insertion_failed", e));
}
pub fn outcome(snapshot: &Snapshot, cancelled: bool) -> Outcome {
    if cancelled {
        Outcome::Cancelled
    } else if snapshot.error.is_some() || snapshot.delivery.uncertain {
        Outcome::InsertionFailed
    } else if snapshot.final_text.as_ref().is_none_or(|s| s.is_empty()) {
        Outcome::NoSpeech
    } else if snapshot.mode == Mode::Scratchpad {
        Outcome::ScratchpadReady
    } else if snapshot.delivery.emitted_chars
        == snapshot.final_text.as_deref().unwrap_or("").chars().count()
    {
        Outcome::Inserted
    } else {
        Outcome::InsertionFailed
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finalized_phrases_form_one_result_without_replaying_previous_text() {
        let mut s = Snapshot::default();
        commit(&mut s, "Hello.");
        assert_eq!(remaining(&s).unwrap(), "Hello.");
        receipt(
            &mut s,
            delivery::Receipt {
                emitted: 6,
                ..Default::default()
            },
        );
        commit(&mut s, "Next phrase.");
        assert_eq!(remaining(&s).unwrap(), " Next phrase.");
        receipt(
            &mut s,
            delivery::Receipt {
                emitted: 13,
                ..Default::default()
            },
        );
        assert_eq!(s.final_text.as_deref(), Some("Hello. Next phrase."));
        assert_eq!(outcome(&s, false), Outcome::Inserted);
        assert_eq!(remaining(&s).unwrap(), "");
    }
    #[test]
    fn known_partial_retry_only_returns_the_suffix() {
        let mut s = Snapshot::default();
        commit(&mut s, "écho");
        receipt(
            &mut s,
            delivery::Receipt {
                emitted: 1,
                error: Some("cancelled".into()),
                uncertain: false,
            },
        );
        assert_eq!(remaining(&s).unwrap(), "cho");
        assert_eq!(outcome(&s, true), Outcome::Cancelled);
        receipt(
            &mut s,
            delivery::Receipt {
                emitted: 3,
                ..Default::default()
            },
        );
        assert_eq!(outcome(&s, false), Outcome::Inserted);
    }
    #[test]
    fn uncertain_failure_retains_result_but_disallows_replay() {
        let mut s = Snapshot::default();
        commit(&mut s, "Keep this");
        receipt(
            &mut s,
            delivery::Receipt {
                emitted: 2,
                uncertain: true,
                error: Some("key release failed".into()),
            },
        );
        assert!(remaining(&s).is_err());
        assert_eq!(s.final_text.as_deref(), Some("Keep this"));
        assert_eq!(outcome(&s, false), Outcome::InsertionFailed);
    }
    #[test]
    fn scratchpad_and_no_speech_do_not_claim_insertion() {
        let mut s = Snapshot::default();
        assert_eq!(outcome(&s, false), Outcome::NoSpeech);
        s.mode = Mode::Scratchpad;
        commit(&mut s, "notes");
        assert_eq!(outcome(&s, false), Outcome::ScratchpadReady);
    }
}
