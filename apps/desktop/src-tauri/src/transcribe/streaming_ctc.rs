//! Adapter for the cache-aware streaming CTC export of ARTPARK-IISc's
//! SraVaani 0.5 live (MIT), a NeMo FastConformer converted to ONNX.
//!
//! The encoder takes a 121-frame window of 128-bin log-mel features plus its
//! attention and convolution caches, and advances 112 frames per call. The
//! graph normalizes each window itself, so features go in unnormalized — the
//! model still loads and runs with the wrong input, it just returns nothing.
use super::ctc::{log_mel, vocabulary};
use ndarray::{concatenate, s, Array2, Axis};
use ort::{session::Session, value::Tensor};
use parakeet_rs::{FeatureCache, PreprocessorConfig};
use std::{fs, mem, path::Path};

const MELS: usize = 128;
const WINDOW: usize = 121;
const SHIFT: usize = 112;
const HOP: usize = 160;
/// A frame needs samples up to this far past its start before it is final.
const LOOKAHEAD: usize = 144;
/// The last window is only decoded once later audio completes it, so a
/// finished utterance is followed by 1.3 s of silence. Without it the tail of
/// the sentence is dropped.
const TAIL_SILENCE: usize = 20_800;
const CHANNEL: [usize; 3] = [17, 70, 1024];
const TIME: [usize; 3] = [17, 1024, 8];
/// Samples kept behind the next frame before the buffer is trimmed.
const TRIM_AT: usize = 16_000;

pub(crate) struct StreamingCtc {
    session: Session,
    features: FeatureCache,
    vocabulary: Vec<String>,
    blank: usize,
    stream: Stream,
}

struct Stream {
    samples: Vec<f32>,
    /// Absolute index of `samples[0]`; older audio has been discarded.
    base: usize,
    /// Log-mel frames computed so far.
    frames: usize,
    /// Computed frames not yet consumed by a window.
    pending: Array2<f32>,
    channel: Vec<f32>,
    time: Vec<f32>,
    channel_len: i64,
    previous: Option<usize>,
    /// Everything recognized since the stream was last reset.
    transcript: String,
}

impl Stream {
    fn new() -> Self {
        Self {
            samples: Vec::new(),
            base: 0,
            frames: 0,
            pending: Array2::zeros((MELS, 0)),
            channel: vec![0.; CHANNEL.iter().product()],
            time: vec![0.; TIME.iter().product()],
            channel_len: 0,
            previous: None,
            transcript: String::new(),
        }
    }
}

impl StreamingCtc {
    pub fn load(dir: &Path) -> Result<Self, String> {
        let (vocabulary, blank) =
            vocabulary(&fs::read_to_string(dir.join("tokens.txt")).map_err(|e| e.to_string())?)?;
        let session = Session::builder()
            .map_err(|e| e.to_string())?
            .with_intra_threads(4)
            .map_err(|e| e.to_string())?
            .commit_from_file(dir.join("model.onnx"))
            .map_err(|e| e.to_string())?;
        let features = FeatureCache::from_config(&PreprocessorConfig {
            feature_size: MELS,
            ..Default::default()
        });
        Ok(Self {
            session,
            features,
            vocabulary,
            blank,
            stream: Stream::new(),
        })
    }

    pub fn reset(&mut self) {
        self.stream = Stream::new();
    }

    /// Feed live audio and return any text it newly completed. Output lags the
    /// audio by about a window plus the model's lookahead.
    pub fn push(&mut self, samples: &[f32]) -> Result<String, String> {
        if samples.iter().any(|x| !x.is_finite()) {
            return Err("Streaming audio contains non-finite samples".into());
        }
        self.stream.samples.extend_from_slice(samples);
        let end = self.stream.base + self.stream.samples.len();
        let complete = end.checked_sub(LOOKAHEAD).map_or(0, |n| n / HOP + 1);
        let mut text = String::new();
        if complete > self.stream.frames {
            let mel = log_mel(
                &self.stream.samples,
                self.stream.base,
                self.stream.frames..complete,
                &self.features,
            )?;
            self.stream.pending = concatenate![Axis(1), self.stream.pending, mel];
            self.stream.frames = complete;
        }
        while self.stream.pending.ncols() >= WINDOW {
            let recognized = self.window()?;
            self.stream.transcript.push_str(&recognized);
            text.push_str(&recognized);
            self.stream.pending = self.stream.pending.slice(s![.., SHIFT..]).to_owned();
        }
        let keep = (self.stream.frames * HOP).saturating_sub(257);
        if keep >= self.stream.base + TRIM_AT {
            self.stream.samples.drain(..keep - self.stream.base);
            self.stream.base = keep;
        }
        Ok(text)
    }

    /// End the utterance: flush the audio still waiting on the model's
    /// lookahead and return everything recognized since the last reset,
    /// leaving the stream clean. When nothing was streamed, decode `samples`
    /// from scratch instead.
    ///
    /// Finishing from the live state costs about one window, where decoding
    /// the whole utterance again would cost as long as listening did.
    pub fn finish(&mut self, samples: &[f32]) -> Result<String, String> {
        let streamed = !self.stream.samples.is_empty() || self.stream.base > 0;
        if !streamed {
            self.reset();
            if samples.is_empty() {
                return Ok(String::new());
            }
            let mut audio = Vec::with_capacity(samples.len() + TAIL_SILENCE);
            audio.extend_from_slice(samples);
            audio.resize(samples.len() + TAIL_SILENCE, 0.);
            let flushed = self.push(&audio);
            return self.take(flushed);
        }
        let flushed = self.push(&[0.; TAIL_SILENCE]);
        self.take(flushed)
    }

    fn take(&mut self, flushed: Result<String, String>) -> Result<String, String> {
        let transcript = mem::take(&mut self.stream.transcript);
        self.reset();
        flushed.map(|_| transcript.trim().to_string())
    }

    fn window(&mut self) -> Result<String, String> {
        let mut input: Vec<f32> = Vec::with_capacity(MELS * WINDOW);
        for row in self.stream.pending.rows() {
            input.extend(row.iter().take(WINDOW).copied());
        }
        let outputs = self
            .session
            .run(ort::inputs! {
                "audio_signal" => Tensor::from_array(([1, MELS, WINDOW], input)).map_err(|e| e.to_string())?,
                "length" => Tensor::from_array(([1], vec![WINDOW as i64])).map_err(|e| e.to_string())?,
                "cache_last_channel" => Tensor::from_array(([1, CHANNEL[0], CHANNEL[1], CHANNEL[2]], mem::take(&mut self.stream.channel))).map_err(|e| e.to_string())?,
                "cache_last_time" => Tensor::from_array(([1, TIME[0], TIME[1], TIME[2]], mem::take(&mut self.stream.time))).map_err(|e| e.to_string())?,
                "cache_last_channel_len" => Tensor::from_array(([1], vec![self.stream.channel_len])).map_err(|e| e.to_string())?,
            })
            .map_err(|e| e.to_string())?;
        // The inputs are gone either way; a failed window leaves caches empty,
        // so the stream must restart before it is used again.
        let (shape, logits) = outputs[0]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if shape.len() != 3 || shape[0] != 1 || shape[2] != self.vocabulary.len() as i64 {
            return Err(format!("Unexpected streaming CTC output shape: {shape:?}"));
        }
        let (_, lengths) = outputs[1]
            .try_extract_tensor::<i64>()
            .map_err(|e| e.to_string())?;
        let frames =
            (*lengths.first().ok_or("Missing encoded length")?).clamp(0, shape[1]) as usize;
        let mut text = String::new();
        for frame in logits.chunks_exact(self.vocabulary.len()).take(frames) {
            if frame.iter().any(|x| !x.is_finite()) {
                return Err("Non-finite streaming CTC logits".into());
            }
            let id = frame
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(b.1))
                .unwrap()
                .0;
            if id != self.blank
                && self.stream.previous != Some(id)
                && self.vocabulary[id] != "<unk>"
            {
                text.push_str(&self.vocabulary[id]);
            }
            self.stream.previous = Some(id);
        }
        let (shape, channel) = outputs[2]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if shape
            .iter()
            .copied()
            .ne([1, CHANNEL[0] as i64, CHANNEL[1] as i64, CHANNEL[2] as i64])
        {
            return Err(format!("Unexpected attention cache shape: {shape:?}"));
        }
        self.stream.channel = channel.to_vec();
        let (shape, time) = outputs[3]
            .try_extract_tensor::<f32>()
            .map_err(|e| e.to_string())?;
        if shape
            .iter()
            .copied()
            .ne([1, TIME[0] as i64, TIME[1] as i64, TIME[2] as i64])
        {
            return Err(format!("Unexpected convolution cache shape: {shape:?}"));
        }
        self.stream.time = time.to_vec();
        let (_, length) = outputs[4]
            .try_extract_tensor::<i64>()
            .map_err(|e| e.to_string())?;
        self.stream.channel_len = *length.first().ok_or("Missing cache length")?;
        let text = text.replace('▁', " ");
        Ok(if self.stream.transcript.is_empty() {
            text.trim_start().to_string()
        } else {
            text
        })
    }
}
