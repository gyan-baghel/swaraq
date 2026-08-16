//! Voice activity detection, used to end an utterance automatically.
//!
//! Backed by Silero VAD through the `silero` crate, which bundles the ONNX
//! model and runs it on the same ONNX Runtime as the speech models — no extra
//! download, no second runtime.
//!
//! **Scope is deliberately narrow.** VAD here decides *when the user stopped
//! talking*; it does not gate which audio reaches the transcriber. Nemotron is
//! a cache-aware streaming model whose encoder carries state across chunks, so
//! silently dropping frames mid-utterance would feed it a discontinuous signal.
//! Trimming is a separate question from endpointing, and only endpointing is
//! solved here.

use silero::{SampleRate, Session, StreamState};

use super::resample::TARGET_RATE;

/// Probability above which a frame counts as speech. Silero's usual operating
/// point; below this, breath and keyboard noise start registering.
const SPEECH_THRESHOLD: f32 = 0.5;

/// Silero emits one probability per 512-sample frame at 16 kHz — 32 ms.
const FRAME_MS: u64 = 32;

pub struct VadConfig {
    /// Trailing silence that ends an utterance.
    pub silence_timeout_ms: u64,
    /// Speech frames required before an utterance is considered started, so a
    /// single click or cough does not arm the endpointer.
    pub onset_frames: usize,
}

impl Default for VadConfig {
    fn default() -> Self {
        Self {
            // Long enough to survive a mid-sentence pause, short enough that
            // finishing does not feel laggy.
            silence_timeout_ms: 1_200,
            onset_frames: 2,
        }
    }
}

/// Tracks whether the speaker has finished.
pub struct Endpointer {
    session: Session,
    stream: StreamState,
    config: VadConfig,
    speech_frames: usize,
    silence_frames: usize,
    heard_speech: bool,
}

/// What the endpointer concluded from the most recent audio.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    /// No speech yet — the user has not started.
    Waiting,
    /// Currently speaking.
    Speaking,
    /// Speech happened and has now stopped for long enough to finish.
    Finished,
}

impl Endpointer {
    pub fn new(config: VadConfig) -> Result<Self, String> {
        let session =
            Session::bundled().map_err(|e| format!("could not load the VAD model: {e}"))?;
        Ok(Self {
            session,
            stream: StreamState::new(SampleRate::Rate16k),
            config,
            speech_frames: 0,
            silence_frames: 0,
            heard_speech: false,
        })
    }

    /// Feed 16 kHz mono audio and ask whether the utterance is over.
    ///
    /// Errors are reported as [`Endpoint::Speaking`] rather than propagated: a
    /// VAD failure must never end someone's dictation early, and the manual
    /// stop always remains available.
    pub fn push(&mut self, samples: &[f32]) -> Endpoint {
        debug_assert_eq!(TARGET_RATE, 16_000, "VAD frame maths assumes 16 kHz");

        let probabilities = match self.session.process_stream(&mut self.stream, samples) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("whisper: VAD inference failed, assuming speech: {e}");
                return Endpoint::Speaking;
            }
        };

        for &p in probabilities {
            if p >= SPEECH_THRESHOLD {
                self.speech_frames += 1;
                self.silence_frames = 0;
                if self.speech_frames >= self.config.onset_frames {
                    self.heard_speech = true;
                }
            } else {
                self.speech_frames = 0;
                // Only count silence once the user has actually said something;
                // otherwise the timeout would expire while they are still
                // getting ready to speak.
                if self.heard_speech {
                    self.silence_frames += 1;
                }
            }
        }

        if !self.heard_speech {
            return Endpoint::Waiting;
        }
        if self.silence_ms() >= self.config.silence_timeout_ms {
            Endpoint::Finished
        } else {
            Endpoint::Speaking
        }
    }

    pub fn silence_ms(&self) -> u64 {
        self.silence_frames as u64 * FRAME_MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_tolerate_a_mid_sentence_pause() {
        let c = VadConfig::default();
        // Natural pauses run to roughly 700 ms; ending sooner would cut people
        // off mid-thought.
        assert!(c.silence_timeout_ms >= 1_000);
        assert!(c.onset_frames >= 2, "a single frame is too twitchy");
    }

    #[test]
    fn silence_is_reported_in_milliseconds_of_frames() {
        // Guards the frame-size assumption: 512 samples at 16 kHz is 32 ms.
        assert_eq!(FRAME_MS, 32);
        assert_eq!(512_000 / TARGET_RATE as u64, FRAME_MS);
    }

    // Behaviour against real audio is covered by `examples/smoke.rs`, which
    // runs the espeak fixture through capture -> resample -> VAD. Constructing
    // an Endpointer loads an ONNX session, which is too heavy for a unit test
    // and unavailable on CI runners without the model cache.
}
