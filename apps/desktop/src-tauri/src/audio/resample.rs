//! Turn whatever the sound card gives us into 16 kHz mono `f32`.
//!
//! The models require exactly 16 kHz mono. Rather than demand that rate from
//! the device — plenty of inputs cannot provide it, and asking often fails
//! outright — capture at the device's native rate and convert here.

use rubato::{FftFixedIn, Resampler};

/// What every speech model in the catalog expects.
pub const TARGET_RATE: u32 = 16_000;

/// Average interleaved channels down to mono.
///
/// Microphones are usually mono already, but some interfaces present a stereo
/// pair with the signal on one side, so averaging beats taking channel 0.
pub fn downmix(interleaved: &[f32], channels: u16) -> Vec<f32> {
    let channels = channels.max(1) as usize;
    if channels == 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// Root mean square of a block, for the level meter.
pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// Streaming resampler to [`TARGET_RATE`].
///
/// Audio arrives in whatever block size the driver chooses, which rarely
/// matches the resampler's fixed input size, so input is buffered until a full
/// block is available. Output is handed to a sink callback rather than
/// returned, so the caller never has to reason about partial blocks.
pub struct FrameResampler {
    /// `None` when the device already runs at the target rate.
    inner: Option<FftFixedIn<f32>>,
    pending: Vec<f32>,
    input_rate: u32,
}

/// How much input the resampler consumes per call. 1024 frames is ~21 ms at
/// 48 kHz — small enough to keep latency invisible, large enough that the FFT
/// is not dominated by per-call overhead.
const CHUNK_IN: usize = 1024;

impl FrameResampler {
    pub fn new(input_rate: u32) -> Result<Self, String> {
        if input_rate == 0 {
            return Err("device reported a zero sample rate".into());
        }
        let inner = if input_rate == TARGET_RATE {
            None
        } else {
            Some(
                FftFixedIn::<f32>::new(
                    input_rate as usize,
                    TARGET_RATE as usize,
                    CHUNK_IN,
                    1,
                    1, // mono: downmix happens before we get here
                )
                .map_err(|e| format!("cannot resample {input_rate} Hz to 16 kHz: {e}"))?,
            )
        };
        Ok(Self {
            inner,
            pending: Vec::with_capacity(CHUNK_IN * 2),
            input_rate,
        })
    }

    /// True when audio passes through untouched.
    pub fn is_passthrough(&self) -> bool {
        self.inner.is_none()
    }

    /// Feed mono samples at the input rate; `sink` receives 16 kHz mono blocks.
    pub fn push(&mut self, input: &[f32], sink: &mut impl FnMut(&[f32])) {
        let Some(resampler) = self.inner.as_mut() else {
            if !input.is_empty() {
                sink(input);
            }
            return;
        };

        self.pending.extend_from_slice(input);
        loop {
            let needed = resampler.input_frames_next();
            if self.pending.len() < needed {
                break;
            }
            let block: Vec<f32> = self.pending.drain(..needed).collect();
            match resampler.process(&[block], None) {
                Ok(out) => {
                    if let Some(channel) = out.first() {
                        if !channel.is_empty() {
                            sink(channel);
                        }
                    }
                }
                Err(e) => {
                    // A resampler error is not recoverable mid-stream, but
                    // dropping one block beats tearing down the recording.
                    eprintln!("whisper: resample failed, dropping block: {e}");
                }
            }
        }
    }

    /// Emit whatever is buffered at the end of an utterance.
    ///
    /// A recording almost never ends on a block boundary, and the tail is
    /// usually the end of a word, so it must not be discarded.
    ///
    /// `FftFixedIn` holds one block internally — the first `process` call after
    /// construction returns nothing — so padding the remainder to a single
    /// block is not enough to get it back out. Silent blocks are pushed until
    /// the expected number of output samples has been produced, and the result
    /// is trimmed to the length the real audio accounts for so the padding does
    /// not show up as trailing silence.
    pub fn flush(&mut self, sink: &mut impl FnMut(&[f32])) {
        let input_rate = self.input_rate;
        let Some(resampler) = self.inner.as_mut() else {
            if !self.pending.is_empty() {
                let tail = std::mem::take(&mut self.pending);
                sink(&tail);
            }
            return;
        };
        if self.pending.is_empty() {
            return;
        }

        let real_frames = self.pending.len();
        let expected =
            (real_frames as f64 * TARGET_RATE as f64 / input_rate as f64).round() as usize;

        let mut collected: Vec<f32> = Vec::with_capacity(expected + 512);
        let mut block = std::mem::take(&mut self.pending);

        // Bounded: one block of latency plus slack. Without a cap a resampler
        // that never produces output would spin here forever.
        for _ in 0..4 {
            let needed = resampler.input_frames_next();
            block.resize(needed, 0.0);
            match resampler.process(&[std::mem::take(&mut block)], None) {
                Ok(out) => {
                    if let Some(channel) = out.first() {
                        collected.extend_from_slice(channel);
                    }
                }
                Err(e) => {
                    eprintln!("whisper: resample flush failed: {e}");
                    break;
                }
            }
            if collected.len() >= expected {
                break;
            }
        }

        collected.truncate(expected);
        if !collected.is_empty() {
            sink(&collected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mono_passes_through_untouched() {
        let samples = [0.1, -0.2, 0.3];
        assert_eq!(downmix(&samples, 1), samples);
    }

    #[test]
    fn stereo_averages_rather_than_taking_one_side() {
        // Signal on the left channel only: taking channel 0 would give full
        // amplitude, dropping channel 0 would give silence. Averaging halves it.
        let interleaved = [1.0, 0.0, 1.0, 0.0];
        assert_eq!(downmix(&interleaved, 2), vec![0.5, 0.5]);
    }

    #[test]
    fn downmix_ignores_a_trailing_partial_frame() {
        // Drivers can hand over a buffer that is not a whole number of frames.
        assert_eq!(downmix(&[1.0, 1.0, 0.5], 2), vec![1.0]);
    }

    #[test]
    fn zero_channels_is_treated_as_mono_not_a_divide_by_zero() {
        assert_eq!(downmix(&[0.4], 0), vec![0.4]);
    }

    #[test]
    fn rms_of_silence_is_zero_and_of_full_scale_is_one() {
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(rms(&[0.0; 16]), 0.0);
        assert!((rms(&[1.0, -1.0, 1.0, -1.0]) - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn matching_rate_skips_the_resampler_entirely() {
        let r = FrameResampler::new(TARGET_RATE).unwrap();
        assert!(r.is_passthrough());
        assert!(!FrameResampler::new(48_000).unwrap().is_passthrough());
    }

    #[test]
    fn passthrough_forwards_samples_verbatim() {
        let mut r = FrameResampler::new(TARGET_RATE).unwrap();
        let mut got = Vec::new();
        r.push(&[0.1, 0.2, 0.3], &mut |b| got.extend_from_slice(b));
        assert_eq!(got, vec![0.1, 0.2, 0.3]);
    }

    #[test]
    fn resampling_48k_to_16k_yields_roughly_a_third_of_the_samples() {
        let mut r = FrameResampler::new(48_000).unwrap();
        let input = vec![0.0f32; 48_000]; // one second
        let mut produced = 0usize;
        r.push(&input, &mut |b| produced += b.len());
        r.flush(&mut |b| produced += b.len());
        // One second at 16 kHz, within a block of slack for FFT framing.
        assert!(
            (15_000..=17_000).contains(&produced),
            "expected ~16000 samples, got {produced}"
        );
    }

    #[test]
    fn a_short_tail_is_not_swallowed() {
        // Less than one resampler block: push alone emits nothing, flush must
        // still produce the audio rather than dropping the end of a word.
        let mut r = FrameResampler::new(48_000).unwrap();
        let mut during_push = 0usize;
        r.push(&vec![0.5f32; 100], &mut |b| during_push += b.len());
        assert_eq!(during_push, 0);

        let mut after_flush = 0usize;
        r.flush(&mut |b| after_flush += b.len());
        assert!(after_flush > 0, "flush dropped the tail");
    }

    #[test]
    fn flushing_twice_does_not_replay_the_tail() {
        // Each session builds a fresh resampler, so there is no `reset`; what
        // matters instead is that a second flush is inert rather than emitting
        // the previous utterance again.
        let mut r = FrameResampler::new(48_000).unwrap();
        r.push(&vec![0.5f32; 100], &mut |_| {});
        let mut first = 0usize;
        r.flush(&mut |b| first += b.len());
        assert!(first > 0);

        let mut second = 0usize;
        r.flush(&mut |b| second += b.len());
        assert_eq!(second, 0, "stale audio leaked into the next utterance");
    }
}
