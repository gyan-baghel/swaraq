//! Observable session state. No audio, insertion, or persistence implementation.
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Phase {
    Idle,
    Starting,
    Listening,
    Transcribing,
    Inserting,
    Completed,
    Cancelled,
    Error,
}
impl Phase {
    pub fn terminal(self) -> bool {
        matches!(
            self,
            Self::Idle | Self::Completed | Self::Cancelled | Self::Error
        )
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Mode {
    Dictation,
    Scratchpad,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Outcome {
    Inserted,
    ScratchpadReady,
    NoSpeech,
    InsertionFailed,
    Cancelled,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionError {
    pub code: String,
    pub message: String,
}
impl SessionError {
    pub fn new(code: &str, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HistoryStatus {
    NotRequested,
    Pending,
    Saved,
    Failed,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryState {
    pub status: HistoryStatus,
    pub error: Option<SessionError>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub session_id: Option<String>,
    pub revision: u64,
    pub mode: Mode,
    pub phase: Phase,
    pub partial_text: String,
    pub final_text: Option<String>,
    pub outcome: Option<Outcome>,
    pub error: Option<SessionError>,
    pub history: HistoryState,
    pub requested_delivery: String,
    pub applied_delivery: String,
    pub delivery: crate::dictation::delivery::Delivery,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            session_id: None,
            revision: 0,
            mode: Mode::Dictation,
            phase: Phase::Idle,
            partial_text: String::new(),
            final_text: None,
            outcome: None,
            error: None,
            requested_delivery: "final-on-stop".into(),
            applied_delivery: "final-on-stop".into(),
            delivery: Default::default(),
            history: HistoryState {
                status: HistoryStatus::NotRequested,
                error: None,
            },
        }
    }
}
impl Snapshot {
    pub fn matches(&self, id: &str) -> Result<(), String> {
        if self.session_id.as_deref() == Some(id) {
            Ok(())
        } else {
            Err("stale session".into())
        }
    }
    pub fn begin(&mut self, id: String, mode: Mode) -> Result<(), String> {
        if id.is_empty() || id.len() > 128 {
            return Err("invalid session identity".into());
        }
        if !self.phase.terminal() || self.session_id.as_ref() == Some(&id) {
            return Err("session already started".into());
        }
        *self = Self {
            session_id: Some(id),
            revision: self.revision + 1,
            mode,
            phase: Phase::Starting,
            ..Self::default()
        };
        Ok(())
    }
    #[cfg(test)]
    pub fn prepare(&mut self, text: String) -> Result<bool, String> {
        if self.phase != Phase::Transcribing {
            if self.final_text.as_ref() == Some(&text)
                && matches!(self.phase, Phase::Inserting | Phase::Completed)
            {
                return Ok(false);
            }
            return Err("result cannot be prepared in this phase".into());
        }
        self.partial_text.clear();
        self.final_text = Some(text.clone());
        if text.is_empty() {
            self.phase = Phase::Completed;
            self.outcome = Some(Outcome::NoSpeech);
        } else if self.mode == Mode::Scratchpad {
            self.phase = Phase::Completed;
            self.outcome = Some(Outcome::ScratchpadReady);
        } else {
            self.phase = Phase::Inserting;
        }
        self.revision += 1;
        Ok(true)
    }
    #[cfg(test)]
    pub fn insertion(&mut self, error: Option<SessionError>) -> Result<bool, String> {
        let outcome = if error.is_some() {
            Outcome::InsertionFailed
        } else {
            Outcome::Inserted
        };
        if self.outcome == Some(outcome) && self.error == error {
            return Ok(false);
        }
        if self.phase != Phase::Inserting {
            return Err("insertion result out of order".into());
        }
        self.phase = if error.is_some() {
            Phase::Error
        } else {
            Phase::Completed
        };
        self.outcome = Some(outcome);
        self.error = error;
        self.revision += 1;
        Ok(true)
    }
    #[cfg(test)]
    pub fn history(
        &mut self,
        status: HistoryStatus,
        error: Option<SessionError>,
    ) -> Result<bool, String> {
        if self.history.status == status && self.history.error == error {
            return Ok(false);
        }
        if !matches!(
            self.outcome,
            Some(Outcome::Inserted | Outcome::InsertionFailed | Outcome::ScratchpadReady)
        ) {
            return Err("history result out of order".into());
        }
        let valid = matches!(
            (self.history.status, status),
            (HistoryStatus::NotRequested, HistoryStatus::Pending)
                | (
                    HistoryStatus::Pending,
                    HistoryStatus::Saved | HistoryStatus::Failed | HistoryStatus::NotRequested
                )
        );
        if !valid || (status == HistoryStatus::Failed) != error.is_some() {
            return Err("invalid history transition".into());
        }
        self.history = HistoryState { status, error };
        self.revision += 1;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_contract_matches_frontend_fixture() {
        let mut s = transcribing();
        s.revision += 1;
        s.prepare("hello".into()).unwrap();
        s.insertion(Some(SessionError::new("insertion_failed", "failed")))
            .unwrap();
        s.history(HistoryStatus::Pending, None).unwrap();
        s.history(HistoryStatus::Saved, None).unwrap();
        let actual = serde_json::to_value(vec![Snapshot::default(), s]).unwrap();
        let expected: serde_json::Value =
            serde_json::from_str(include_str!("../../tests/fixtures/session.json")).unwrap();
        assert_eq!(actual, expected);
    }
    fn transcribing() -> Snapshot {
        let mut s = Snapshot::default();
        s.begin("a".into(), Mode::Dictation).unwrap();
        s.phase = Phase::Transcribing;
        s
    }
    #[test]
    fn completion_requires_actual_insertion() {
        let mut s = transcribing();
        s.prepare("hello".into()).unwrap();
        assert_eq!(s.phase, Phase::Inserting);
        assert_eq!(s.outcome, None);
        s.insertion(Some(SessionError::new("insertion_failed", "failed")))
            .unwrap();
        assert_eq!(s.final_text.as_deref(), Some("hello"));
        s.history(HistoryStatus::Pending, None).unwrap();
        s.history(HistoryStatus::Saved, None).unwrap();
        assert_eq!(s.outcome, Some(Outcome::InsertionFailed));
        assert!(s.insertion(None).is_err());
    }
    #[test]
    fn revisions_continue_across_sessions_and_stale_reports_are_rejected() {
        let mut s = transcribing();
        s.prepare("".into()).unwrap();
        let r = s.revision;
        s.begin("b".into(), Mode::Scratchpad).unwrap();
        assert!(s.revision > r);
        assert!(s.matches("a").is_err());
        assert!(s.insertion(None).is_err());
    }
    #[test]
    fn duplicate_reports_do_not_advance_revision() {
        let mut s = transcribing();
        s.prepare("hello".into()).unwrap();
        s.insertion(None).unwrap();
        let r = s.revision;
        assert!(!s.insertion(None).unwrap());
        assert_eq!(s.revision, r);
        s.history(HistoryStatus::Pending, None).unwrap();
        s.history(
            HistoryStatus::Failed,
            Some(SessionError::new("history_save_failed", "disk")),
        )
        .unwrap();
        assert_eq!(s.outcome, Some(Outcome::Inserted));
    }
    #[test]
    fn scratchpad_and_silence_do_not_claim_insertion() {
        let mut s = transcribing();
        s.mode = Mode::Scratchpad;
        s.prepare("hello".into()).unwrap();
        assert_eq!(s.outcome, Some(Outcome::ScratchpadReady));
        let mut s = transcribing();
        s.prepare("".into()).unwrap();
        assert_eq!(s.outcome, Some(Outcome::NoSpeech));
    }
}
