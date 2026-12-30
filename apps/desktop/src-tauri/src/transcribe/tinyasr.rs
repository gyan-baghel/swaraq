//! Adapter for Telegram's TinyASR (Apache-2.0): an int4 Zipformer that streams
//! text while you speak and re-decodes the open sentence with full context.
//!
//! A model file recognizes in exactly one language per session, chosen from the
//! languages its pack contains (`hi-mr-ur`: Hindi, Marathi, Urdu). TinyASR can
//! pick one itself with a separate language-ID model, but a live session needs
//! its language before the first word, so Swaraq takes it from settings.
//!
//! Two passes, matching how the dictation worker drives a model:
//!
//! * `push` feeds live audio to a [`Session`] and reports the transcript so
//!   far. Unlike the CTC streamers this text is revised as more audio arrives,
//!   so it replaces the previous preview instead of extending it.
//! * `finish` is given the whole endpointed segment and decodes it again with
//!   [`Transcription`], the model's slower full-context pass.
use self_cell::self_cell;
use std::path::Path;
use tinyasr::{Event, Models, Options, Session, Transcription, Word, DEFAULT_BEAM};

/// Languages in the shipped pack, as `(settings locale, TinyASR code)`.
pub(crate) const LANGUAGES: &[(&str, &str)] = &[("hi-IN", "hi"), ("mr-IN", "mr"), ("ur-IN", "ur")];

/// The TinyASR code for a settings value. The setting is shared by every
/// model, so it may hold `auto` or a locale this pack does not have; those
/// fall back to Hindi rather than failing the dictation.
pub(crate) fn language(setting: &str) -> &'static str {
    let primary = setting.split(['-', '_']).next().unwrap_or_default();
    LANGUAGES
        .iter()
        .find(|(_, code)| code.eq_ignore_ascii_case(primary))
        .map_or(LANGUAGES[0].1, |(_, code)| code)
}

self_cell!(
    /// A live session and the models it borrows.
    struct Live {
        owner: Models,
        #[not_covariant]
        dependent: Session,
    }
);

pub(crate) struct TinyAsr {
    live: Live,
    language: &'static str,
    /// Words the session will never change.
    committed: String,
    /// What the session may still revise.
    open: String,
    /// The transcript last handed out, to skip unchanged previews.
    shown: String,
}

fn options() -> Options {
    Options::default()
}

/// Words are separated by spaces except where the model marks them as joined
/// to the previous one (Khmer syllables, Chinese characters).
fn write(out: &mut String, words: &[Word]) {
    for word in words {
        if !out.is_empty() && !word.join {
            out.push(' ');
        }
        out.push_str(&word.text);
    }
}

fn text(words: &[Word]) -> String {
    let mut out = String::new();
    write(&mut out, words);
    out
}

impl TinyAsr {
    /// `dir` holds `model.tzf` and `silero_vad.onnx`, both uncompressed.
    pub fn load(dir: &Path, language: &'static str) -> Result<Self, String> {
        let mut models = Models::load_file(dir.join("model.tzf"), dir.join("silero_vad.onnx"))
            .map_err(|e| format!("Cannot load TinyASR model: {e}"))?;
        models.set_threads(
            std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(4),
        );
        let live = Live::try_new(models, |models| Session::new(models, language, options()))?;
        Ok(Self {
            live,
            language,
            committed: String::new(),
            open: String::new(),
            shown: String::new(),
        })
    }

    fn reset(&mut self) -> Result<(), String> {
        let language = self.language;
        self.live.with_dependent_mut(|models, session| {
            *session = Session::new(models, language, options())?;
            Ok::<(), String>(())
        })?;
        self.committed.clear();
        self.open.clear();
        self.shown.clear();
        Ok(())
    }

    /// Feed live audio. Returns the whole transcript of the current utterance
    /// when it changed, `None` when it did not.
    pub fn push(&mut self, samples: &[f32]) -> Result<Option<String>, String> {
        if samples.iter().any(|x| !x.is_finite()) {
            return Err("Streaming audio contains non-finite samples".into());
        }
        for event in self.live.with_dependent_mut(|_, s| s.push(samples)) {
            match event {
                Event::Commit(words) => {
                    write(&mut self.committed, &words);
                    self.open.clear();
                }
                Event::Replace(words) => self.committed = text(&words),
                Event::Partial { open, tail } => {
                    self.open.clear();
                    write(&mut self.open, &open);
                    write(&mut self.open, &tail);
                }
                Event::Eou { .. } => (),
            }
        }
        let mut now = self.committed.clone();
        if !self.open.is_empty() {
            if !now.is_empty() {
                now.push(' ');
            }
            now.push_str(&self.open);
        }
        if now == self.shown {
            return Ok(None);
        }
        self.shown.clone_from(&now);
        Ok(Some(now))
    }

    /// Decode a finished segment with full context, then start the next
    /// utterance with a clean live session.
    pub fn finish(&mut self, samples: &[f32]) -> Result<String, String> {
        let result = self.transcribe(samples);
        self.reset()?;
        result
    }

    fn transcribe(&self, samples: &[f32]) -> Result<String, String> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        if samples.iter().any(|x| !x.is_finite()) {
            return Err("Audio contains non-finite samples".into());
        }
        let mut job = Transcription::new(self.live.borrow_owner(), self.language, DEFAULT_BEAM)?;
        job.push(samples);
        job.finish();
        let mut out = String::new();
        for piece in job {
            write(&mut out, &piece);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_language_maps_to_a_pack_language() {
        assert_eq!(language("mr-IN"), "mr");
        assert_eq!(language("ur"), "ur");
        assert_eq!(language("UR_PK"), "ur");
        // Shared setting values this pack cannot honour fall back to Hindi.
        assert_eq!(language("auto"), "hi");
        assert_eq!(language("en-US"), "hi");
        assert_eq!(language(""), "hi");
    }

    /// Needs the real model: `TINYASR_DIR` holds `model.tzf` and
    /// `silero_vad.onnx`, `TINYASR_AUDIO` is raw little-endian f32, 16 kHz mono.
    /// `cargo test -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn recognizes_speech() {
        let dir = std::env::var("TINYASR_DIR").expect("TINYASR_DIR");
        let audio = std::fs::read(std::env::var("TINYASR_AUDIO").expect("TINYASR_AUDIO")).unwrap();
        let samples: Vec<f32> = audio
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let mut model = TinyAsr::load(Path::new(&dir), "hi").unwrap();
        let mut last = String::new();
        let mut updates = 0;
        // 20 ms blocks, as the capture thread delivers them.
        for block in samples.chunks(320) {
            if let Some(text) = model.push(block).unwrap() {
                updates += 1;
                last = text;
            }
        }
        println!("preview ({updates} updates): {last}");
        let text = model.finish(&samples).unwrap();
        println!("final: {text}");
        assert!(!text.is_empty());
        assert!(updates > 0, "no live preview was produced");
        // The session is reusable after finishing.
        assert!(model.push(&samples[..16_000]).is_ok());
    }
}
