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
    Failed,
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
    pub delivery_fallback: Option<SessionError>,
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
            delivery_fallback: None,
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
}
