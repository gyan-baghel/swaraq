use super::*;
use crate::transcribe::{is_installed, load_engine, model_dir, spec, Arch, Engine};
use parakeet_rs::{Nemotron, NemotronMode};
pub trait Decode {
    fn preview(&mut self, samples: &[f32]) -> Result<Option<String>, String>;
    fn finalize(&mut self, samples: &[f32]) -> Result<String, String>;
}
pub enum Decoder {
    Streaming(Box<Nemotron>),
    Buffered(Box<Engine>, String),
}
impl Decoder {
    pub fn load(app: &AppHandle, settings: &serde_json::Value) -> Result<Self, String> {
        let loading = Measurement::start("model.load");
        let m = spec(settings["model"].as_str().unwrap_or_default())?;
        if !is_installed(app, m) {
            return Err(format!("Model '{}' is not downloaded yet", m.label));
        }
        let dir = model_dir(app, m.id)?;
        let language = settings["language"].as_str().unwrap_or("auto");
        let result = if m.arch == Arch::Nemotron {
            let mut model = Nemotron::from_pretrained(dir, None).map_err(|e| e.to_string())?;
            if model.mode() == NemotronMode::Multilingual {
                model.set_target_lang(language).map_err(|e| e.to_string())?;
            }
            Ok(Self::Streaming(Box::new(model)))
        } else {
            Ok(Self::Buffered(
                Box::new(load_engine(&dir, m.arch)?),
                language.into(),
            ))
        };
        loading.finish();
        result
    }
}
impl Decode for Decoder {
    fn preview(&mut self, samples: &[f32]) -> Result<Option<String>, String> {
        match self {
            Self::Streaming(model) => model
                .transcribe_chunk(samples)
                .map(Some)
                .map_err(|e| e.to_string()),
            Self::Buffered(_, _) => Ok(None),
        }
    }
    fn finalize(&mut self, samples: &[f32]) -> Result<String, String> {
        // Full-segment decode handles the sub-chunk tail that streaming push cannot flush.
        match self {
            Self::Streaming(model) => {
                let result = model.transcribe_audio(samples).map_err(|e| e.to_string());
                model.reset();
                result
            }
            Self::Buffered(engine, language) => engine.run(samples.to_vec(), language),
        }
    }
}

/// No provisional transcript is allowed past this boundary. Cancellation is
/// checked after inference as well, because inference itself is not interruptible.
pub(super) fn phrase(
    decoder: &mut impl Decode,
    formatter: &formatting::Formatter,
    samples: &[f32],
    cancel: &AtomicBool,
) -> Result<Option<String>, String> {
    if cancel.load(Ordering::SeqCst) {
        return Ok(None);
    }
    let text = formatter.format(&decoder.finalize(samples)?);
    Ok((!cancel.load(Ordering::SeqCst) && !text.is_empty()).then_some(text))
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Fake<'a> {
        cancel: &'a AtomicBool,
        cancel_in_decode: bool,
        fail: bool,
        seen: usize,
    }
    impl Decode for Fake<'_> {
        fn preview(&mut self, _: &[f32]) -> Result<Option<String>, String> {
            Ok(Some("tentative".into()))
        }
        fn finalize(&mut self, samples: &[f32]) -> Result<String, String> {
            self.seen = samples.len();
            if self.cancel_in_decode {
                self.cancel.store(true, Ordering::SeqCst);
            }
            if self.fail {
                Err("decoder failed".into())
            } else {
                Ok(" finished phrase ".into())
            }
        }
    }
    #[test]
    fn stop_finalization_passes_the_subchunk_tail_to_decoder() {
        let cancel = AtomicBool::new(false);
        let formatter = formatting::Formatter::new(&json!({})).unwrap();
        let mut decoder = Fake {
            cancel: &cancel,
            cancel_in_decode: false,
            fail: false,
            seen: 0,
        };
        assert_eq!(
            phrase(&mut decoder, &formatter, &[0.1; 73], &cancel)
                .unwrap()
                .as_deref(),
            Some("finished phrase")
        );
        assert_eq!(decoder.seen, 73);
    }
    #[test]
    fn cancellation_during_inference_discards_the_pending_phrase() {
        let cancel = AtomicBool::new(false);
        let formatter = formatting::Formatter::new(&json!({})).unwrap();
        let mut decoder = Fake {
            cancel: &cancel,
            cancel_in_decode: true,
            fail: false,
            seen: 0,
        };
        assert!(phrase(&mut decoder, &formatter, &[0.1; 100], &cancel)
            .unwrap()
            .is_none());
    }
    #[test]
    fn decoder_failure_does_not_replace_the_committed_result() {
        let cancel = AtomicBool::new(false);
        let formatter = formatting::Formatter::new(&json!({})).unwrap();
        let mut decoder = Fake {
            cancel: &cancel,
            cancel_in_decode: false,
            fail: true,
            seen: 0,
        };
        let mut snapshot = Snapshot::default();
        flow::commit(&mut snapshot, "Earlier phrase");
        assert!(phrase(&mut decoder, &formatter, &[0.1; 100], &cancel).is_err());
        assert_eq!(snapshot.final_text.as_deref(), Some("Earlier phrase"));
    }
}
