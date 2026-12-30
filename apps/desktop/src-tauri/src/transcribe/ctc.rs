//! Adapter for entropora's NeMo Parakeet 110M CTC export (CC-BY-4.0).
//! The encoder accepts 80-bin NeMo features and a tokens.txt vocabulary.
use ndarray::Array2;
use ort::{session::Session, value::Tensor};
use parakeet_rs::{FeatureCache, PreprocessorConfig};
use std::{f32::consts::PI, fs, ops::Range, path::Path};

pub(crate) struct Ctc {
    session: Session,
    features: FeatureCache,
    vocabulary: Vec<String>,
    blank: usize,
}
impl Ctc {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let (vocabulary, blank) =
            vocabulary(&fs::read_to_string(dir.join("tokens.txt")).map_err(|e| e.to_string())?)?;
        let session = Session::builder()
            .map_err(|e| e.to_string())?
            .with_intra_threads(4)
            .map_err(|e| e.to_string())?
            .commit_from_file(dir.join("encoder.int8.onnx"))
            .map_err(|e| e.to_string())?;
        let features = FeatureCache::from_config(&PreprocessorConfig {
            feature_size: 80,
            ..Default::default()
        });
        Ok(Self {
            session,
            features,
            vocabulary,
            blank,
        })
    }
    pub fn transcribe(&mut self, samples: &[f32]) -> Result<String, String> {
        if samples.is_empty() {
            return Ok(String::new());
        }
        if samples.iter().any(|x| !x.is_finite()) {
            return Err("CTC audio contains non-finite samples".into());
        }
        let mut features = log_mel(samples, 0, 0..samples.len() / 160 + 1, &self.features)?;
        normalize(&mut features);
        let frames = features.ncols();
        let input = Tensor::from_array(([1, 80, frames], features.into_raw_vec_and_offset().0))
            .map_err(|e| e.to_string())?;
        let length = Tensor::from_array(([1], vec![frames as i64])).map_err(|e| e.to_string())?;
        let outputs = self
            .session
            .run(ort::inputs![input, length])
            .map_err(|e| e.to_string())?;
        let (shape, logits) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if shape.len() != 3 || shape[0] != 1 || shape[2] != self.vocabulary.len() as i64 {
            return Err(format!("Unexpected CTC output shape: {shape:?}"));
        }
        decode(logits, &self.vocabulary, self.blank)
    }
}

pub(super) fn vocabulary(text: &str) -> Result<(Vec<String>, usize), String> {
    let mut entries = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let (token, id) = line.rsplit_once(' ').ok_or("Malformed CTC token entry")?;
        let id: usize = id.trim().parse().map_err(|_| "Invalid CTC token ID")?;
        if id != entries.len() || token.is_empty() {
            return Err("CTC token IDs must be contiguous and unique".into());
        }
        entries.push(token.to_string());
    }
    let blank = entries
        .iter()
        .position(|t| t == "<blk>")
        .ok_or("Missing CTC blank token")?;
    if entries.iter().filter(|t| t.as_str() == "<blk>").count() != 1 {
        return Err("Duplicate CTC blank token".into());
    }
    Ok((entries, blank))
}

fn decode(logits: &[f32], vocabulary: &[String], blank: usize) -> Result<String, String> {
    if vocabulary.is_empty()
        || blank >= vocabulary.len()
        || !logits.len().is_multiple_of(vocabulary.len())
    {
        return Err("Invalid CTC logits or vocabulary".into());
    }
    let mut previous = None;
    let mut text = String::new();
    for frame in logits.chunks_exact(vocabulary.len()) {
        if frame.iter().any(|x| !x.is_finite()) {
            return Err("Non-finite CTC logits".into());
        }
        let id = frame
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap()
            .0;
        if id != blank && previous != Some(id) && vocabulary[id] != "<unk>" {
            text.push_str(&vocabulary[id]);
        }
        previous = Some(id);
    }
    Ok(text.replace('▁', " ").trim().to_string())
}

// NeMo log-mel frontend: 16 kHz, preemphasis .97, centered 512-point FFT,
// symmetric 400-sample Hann window, 160-sample hop, Slaney mel bank and
// additive log guard 2^-24. Reuse parakeet-rs's filterbank/FFT plan; its
// extraction function is private.
//
// `samples[0]` is absolute sample `base`, and `frames` are absolute frame
// numbers, so a streaming caller can compute new frames as audio arrives and
// discard samples it no longer needs. Frame `f` reads absolute samples
// `160 f - 257 .. 160 f + 144`; anything outside the buffer is silence, which
// is only correct once the buffer ends where the audio really ends.
pub(super) fn log_mel(
    samples: &[f32],
    base: usize,
    frames: Range<usize>,
    cache: &FeatureCache,
) -> Result<Array2<f32>, String> {
    let end = (base + samples.len()) as isize;
    let at = |a: isize| {
        if a < base as isize || a >= end {
            0.
        } else {
            samples[a as usize - base]
        }
    };
    let window: Vec<f32> = (0..400)
        .map(|i| 0.5 - 0.5 * (2. * PI * i as f32 / 399.).cos())
        .collect();
    let mut spectrum = Array2::<f32>::zeros((257, frames.len()));
    let mut input = vec![0.; 512];
    let mut output = cache.fft_plan.make_output_vec();
    let mut scratch = cache.fft_plan.make_scratch_vec();
    for (column, frame) in frames.enumerate() {
        input.fill(0.);
        for (i, slot) in input.iter_mut().take(400).enumerate() {
            let a = (frame * 160 + i) as isize - 256;
            let emphasized = if a < 0 || a >= end {
                0.
            } else {
                at(a) - if a > 0 { 0.97 * at(a - 1) } else { 0. }
            };
            *slot = emphasized * window[i];
        }
        cache
            .fft_plan
            .process_with_scratch(&mut input, &mut output, &mut scratch)
            .map_err(|e| e.to_string())?;
        for (bin, value) in output.iter().enumerate() {
            spectrum[[bin, column]] = value.norm_sqr();
        }
    }
    Ok(cache
        .mel_basis
        .dot(&spectrum)
        .mapv(|x| (x + 2.0f32.powi(-24)).ln()))
}

/// Per-bin sample-variance normalization over the whole utterance.
fn normalize(mel: &mut Array2<f32>) {
    let frames = mel.ncols();
    if frames > 1 {
        for mut bin in mel.rows_mut() {
            let mean = bin.iter().sum::<f32>() / frames as f32;
            let variance =
                bin.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / (frames - 1) as f32;
            let scale = variance.sqrt() + 1e-5;
            for x in &mut bin {
                *x = (*x - mean) / scale;
            }
        }
    }
}
