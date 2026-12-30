//! The only module that imports TinyASR.
//!
//! TinyASR recognises in exactly one language per decode, chosen from the languages inside the
//! model file. The engine owns the loaded [`Models`], which are read-only, and creates a fresh
//! [`Transcription`] for every request, so nothing carries over between dictations.

use super::catalog::Pack;
use super::source::ModelInput;
use crate::error::{Error, Result};
use std::time::{Duration, Instant};
use tinyasr::{DEFAULT_BEAM, Models, Transcription, Word};

pub const SAMPLE_RATE: u32 = 16_000;

pub struct Engine {
    models: Models,
    language: &'static str,
}

/// A decoded piece, and how much audio had been given to the decoder when it appeared.
#[derive(Debug, Clone)]
pub struct Piece {
    pub text: String,
    pub audio_pushed_s: f32,
}

/// The result of decoding while the audio is still arriving (risk 5 in docs/Architecture.md).
#[derive(Debug, Clone)]
pub struct Incremental {
    pub text: String,
    /// Pieces that came out **before** the end of the audio was announced.
    pub before_finish: Vec<Piece>,
    /// Pieces that only came out after it.
    pub after_finish: Vec<Piece>,
    /// Time spent from announcing the end of the audio until the last piece: what a user waits for
    /// after releasing the key.
    pub tail_latency: Duration,
}

impl Engine {
    /// Load a pack for one of its languages. `language` is a TinyASR code from the catalog.
    pub fn load(input: ModelInput, pack: &Pack, language: &str) -> Result<Self> {
        let language = pack
            .language_code(language)
            .ok_or_else(|| Error::UnknownLanguage {
                language: language.to_string(),
                pack: pack.id.to_string(),
                available: pack
                    .languages
                    .iter()
                    .map(|(_, code)| *code)
                    .collect::<Vec<_>>()
                    .join(", "),
            })?;
        let ModelInput::Files { asr, vad } = input;
        let mut models = Models::load_file(&asr, &vad).map_err(|e| Error::Model(e.to_string()))?;
        models.set_threads(
            std::thread::available_parallelism()
                .map_or(1, |n| n.get())
                .min(4),
        );
        Ok(Self { models, language })
    }

    pub fn language(&self) -> &'static str {
        self.language
    }

    /// Switch language. The models stay loaded, so this costs nothing.
    pub fn set_language(&mut self, pack: &Pack, language: &str) -> Result<()> {
        self.language = pack
            .language_code(language)
            .ok_or_else(|| Error::UnknownLanguage {
                language: language.to_string(),
                pack: pack.id.to_string(),
                available: pack
                    .languages
                    .iter()
                    .map(|(_, code)| *code)
                    .collect::<Vec<_>>()
                    .join(", "),
            })?;
        Ok(())
    }

    /// Decode a whole recording (16 kHz, mono, `f32` in -1..1) with full context.
    pub fn transcribe(&self, samples: &[f32]) -> Result<String> {
        check(samples)?;
        if samples.is_empty() {
            return Ok(String::new());
        }
        let mut job = self.job()?;
        job.push(samples);
        job.finish();
        let mut out = String::new();
        for piece in job {
            write(&mut out, &piece);
        }
        Ok(out)
    }

    /// Decode while the audio is still arriving: push `chunk` samples at a time and collect every
    /// piece that is ready after each push. Used to find out how much of the work is already done
    /// when the user releases the key.
    pub fn transcribe_incremental(&self, samples: &[f32], chunk: usize) -> Result<Incremental> {
        check(samples)?;
        let mut job = self.job()?;
        let mut text = String::new();
        let mut before = Vec::new();
        let mut pushed = 0usize;

        for block in samples.chunks(chunk.max(1)) {
            job.push(block);
            pushed += block.len();
            for words in job.by_ref() {
                let piece = piece(&words, pushed);
                append(&mut text, &piece.text);
                before.push(piece);
            }
        }

        let started = Instant::now();
        job.finish();
        let mut after = Vec::new();
        for words in job {
            let piece = piece(&words, pushed);
            append(&mut text, &piece.text);
            after.push(piece);
        }
        Ok(Incremental {
            text,
            before_finish: before,
            after_finish: after,
            tail_latency: started.elapsed(),
        })
    }

    fn job(&self) -> Result<Transcription<'_>> {
        Transcription::new(&self.models, self.language, DEFAULT_BEAM).map_err(Error::Recognition)
    }
}

fn check(samples: &[f32]) -> Result<()> {
    if samples.iter().any(|x| !x.is_finite()) {
        return Err(Error::Recognition(
            "audio contains non-finite samples".into(),
        ));
    }
    Ok(())
}

fn piece(words: &[Word], pushed: usize) -> Piece {
    let mut text = String::new();
    write(&mut text, words);
    Piece {
        text,
        audio_pushed_s: pushed as f32 / SAMPLE_RATE as f32,
    }
}

fn append(out: &mut String, piece: &str) {
    if !out.is_empty() && !piece.is_empty() {
        out.push(' ');
    }
    out.push_str(piece);
}

/// Words are separated by spaces except where the model marks them as joined to the previous one
/// (Khmer syllables, Chinese characters).
fn write(out: &mut String, words: &[Word]) {
    for word in words {
        if !out.is_empty() && !word.join {
            out.push(' ');
        }
        out.push_str(&word.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(text: &str, join: bool) -> Word {
        Word {
            text: text.into(),
            start: 0.0,
            end: 0.0,
            join,
        }
    }

    #[test]
    fn words_are_spaced_unless_joined() {
        let mut out = String::new();
        write(&mut out, &[word("नमस्ते", false), word("दुनिया", false)]);
        assert_eq!(out, "नमस्ते दुनिया");

        let mut out = String::new();
        write(&mut out, &[word("你", false), word("好", true)]);
        assert_eq!(out, "你好");
    }

    #[test]
    fn pieces_are_joined_with_one_space() {
        let mut out = String::new();
        append(&mut out, "एक.");
        append(&mut out, "");
        append(&mut out, "दो.");
        assert_eq!(out, "एक. दो.");
    }

    #[test]
    fn non_finite_audio_is_refused() {
        assert!(check(&[0.0, f32::NAN]).is_err());
        assert!(check(&[0.0, 0.5, -1.0]).is_ok());
    }
}
