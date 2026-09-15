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
    } else if snapshot
        .error
        .as_ref()
        .is_some_and(|e| e.code != "insertion_failed")
    {
        Outcome::Failed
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
