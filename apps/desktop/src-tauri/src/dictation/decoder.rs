use super::*;
use crate::transcribe::{is_installed, load_engine, model_dir, spec, Arch, Engine, Preview};
use parakeet_rs::{Nemotron, NemotronMode};
pub trait Decode {
    fn preview(&mut self, samples: &[f32]) -> Result<Option<Preview>, String>;
    fn finalize(&mut self, samples: &[f32]) -> Result<String, String>;
}
pub enum Decoder {
    Streaming(Box<Nemotron>),
    Buffered(Box<Engine>, String),
}
impl Decoder {
    pub fn load(app: &AppHandle, settings: &serde_json::Value) -> Result<Self, String> {
        let m = spec(settings["model"].as_str().unwrap_or_default())?;
        if !is_installed(app, m) {
            return Err(format!("Model '{}' is not downloaded yet", m.label));
        }
        let dir = model_dir(app, m.id)?;
        let language = settings["language"].as_str().unwrap_or("auto");
        if m.arch == Arch::Nemotron {
            let mut model = Nemotron::from_pretrained(dir, None).map_err(|e| e.to_string())?;
            if model.mode() == NemotronMode::Multilingual {
                model.set_target_lang(language).map_err(|e| e.to_string())?;
            }
            Ok(Self::Streaming(Box::new(model)))
        } else {
            Ok(Self::Buffered(
                Box::new(load_engine(&dir, m.arch, language)?),
                language.into(),
            ))
        }
    }
}
impl Decode for Decoder {
    fn preview(&mut self, samples: &[f32]) -> Result<Option<Preview>, String> {
        match self {
            Self::Streaming(model) => model
                .transcribe_chunk(samples)
                .map(|t| Some(Preview::Append(t)))
                .map_err(|e| e.to_string()),
            Self::Buffered(engine, _) => engine.preview(samples),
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
