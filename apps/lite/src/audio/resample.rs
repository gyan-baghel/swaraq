//! Sample-rate conversion to the 16 kHz TinyASR expects.
//!
//! Whole recordings are converted in one call with rubato's FFT resampler: the ratio is fixed, so
//! it is both fast and high quality. [`Stream`] does the same for audio that is still arriving
//! (live mode), a block at a time, and gives the same samples.

use crate::asr::engine::SAMPLE_RATE;
use crate::error::{Error, Result};
use audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Resampler};

/// Frames per FFT chunk. Large enough to be efficient, small enough that the delay is trimmed away
/// by `process_all` anyway.
const CHUNK: usize = 1024;

/// Convert mono samples at `rate` Hz to 16 kHz. A recording that is already 16 kHz is returned
/// untouched.
pub fn to_16k(samples: Vec<f32>, rate: u32) -> Result<Vec<f32>> {
    if rate == SAMPLE_RATE || samples.is_empty() {
        return Ok(samples);
    }
    let fail =
        |reason: String| Error::Recognition(format!("resampling {rate} Hz to 16 kHz: {reason}"));
    let mut resampler = Fft::<f32>::new(
        rate as usize,
        SAMPLE_RATE as usize,
        CHUNK,
        1,
        FixedSync::Input,
    )
    .map_err(|e| fail(e.to_string()))?;
    let input =
        InterleavedSlice::new(&samples, 1, samples.len()).map_err(|e| fail(e.to_string()))?;
    let output = resampler
        .process_all(&input, samples.len(), None)
        .map_err(|e| fail(e.to_string()))?;
    Ok(output.take_data())
}

/// Converts audio to 16 kHz as it arrives. Feed it blocks of any size; the filter's delay is
/// dropped once at the start and flushed at the end, so the whole stream comes out the same length
/// and with the same samples as [`to_16k`] gives for the whole recording.
pub struct Stream {
    /// `None` when the input is already 16 kHz.
    resampler: Option<Fft<f32>>,
    rate: u32,
    /// Input not yet enough for one FFT block.
    pending: Vec<f32>,
    /// Filter delay still to be dropped from the output.
    skip: usize,
    total_in: usize,
    emitted: usize,
}

impl Stream {
    pub fn new(rate: u32) -> Result<Self> {
        if rate == SAMPLE_RATE {
            return Ok(Self {
                resampler: None,
                rate,
                pending: Vec::new(),
                skip: 0,
                total_in: 0,
                emitted: 0,
            });
        }
        let resampler = Fft::<f32>::new(
            rate as usize,
            SAMPLE_RATE as usize,
            CHUNK,
            1,
            FixedSync::Input,
        )
        .map_err(|e| Error::Recognition(format!("resampling {rate} Hz to 16 kHz: {e}")))?;
        Ok(Self {
            skip: resampler.output_delay(),
            resampler: Some(resampler),
            rate,
            pending: Vec::new(),
            total_in: 0,
            emitted: 0,
        })
    }

    /// Convert `input`; returns the 16 kHz samples that are ready (possibly none yet).
    pub fn push(&mut self, input: &[f32]) -> Result<Vec<f32>> {
        self.total_in += input.len();
        if self.resampler.is_none() {
            self.emitted += input.len();
            return Ok(input.to_vec());
        }
        self.pending.extend_from_slice(input);
        self.convert()
    }

    /// The audio has ended: flush what the filter still holds. Call once, after the last `push`.
    pub fn finish(&mut self) -> Result<Vec<f32>> {
        let Some(resampler) = &self.resampler else {
            return Ok(Vec::new());
        };
        // Zeros push the last real samples through the filter's delay.
        let flush = resampler.output_delay() * self.rate as usize / SAMPLE_RATE as usize + CHUNK;
        self.pending.resize(self.pending.len() + flush, 0.0);
        let before = self.emitted;
        let mut out = self.convert()?;
        // Everything past the true length is the filter ringing on the zeros.
        let wanted =
            (self.total_in as f64 * f64::from(SAMPLE_RATE) / f64::from(self.rate)).ceil() as usize;
        out.truncate(wanted.saturating_sub(before));
        self.emitted = before + out.len();
        Ok(out)
    }

    fn convert(&mut self) -> Result<Vec<f32>> {
        let fail = |e: String| Error::Recognition(format!("resampling to 16 kHz: {e}"));
        let Some(resampler) = &mut self.resampler else {
            return Ok(Vec::new());
        };
        let mut produced_all = Vec::new();
        loop {
            let need = resampler.input_frames_next();
            if self.pending.len() < need {
                break;
            }
            let block: Vec<f32> = self.pending.drain(..need).collect();
            let mut out = vec![0.0f32; resampler.output_frames_max()];
            let input = InterleavedSlice::new(&block, 1, need).map_err(|e| fail(e.to_string()))?;
            let capacity = out.len();
            let mut output = InterleavedSlice::new_mut(&mut out, 1, capacity)
                .map_err(|e| fail(e.to_string()))?;
            let (_, made) = resampler
                .process_into_buffer(&input, &mut output, None)
                .map_err(|e| fail(e.to_string()))?;
            let mut frames = &out[..made];
            let dropped = self.skip.min(frames.len());
            frames = &frames[dropped..];
            self.skip -= dropped;
            produced_all.extend_from_slice(frames);
        }
        self.emitted += produced_all.len();
        Ok(produced_all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hz: f32, rate: u32, seconds: f32) -> Vec<f32> {
        (0..(rate as f32 * seconds) as usize)
            .map(|n| (n as f32 * hz * std::f32::consts::TAU / rate as f32).sin() * 0.5)
            .collect()
    }

    fn rms(x: &[f32]) -> f32 {
        (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
    }

    /// Feed `x` through a [`Stream`] in blocks of the given sizes, cycling through them.
    fn streamed(x: &[f32], rate: u32, sizes: &[usize]) -> Vec<f32> {
        let mut stream = Stream::new(rate).unwrap();
        let mut out = Vec::new();
        let (mut at, mut k) = (0, 0);
        while at < x.len() {
            let n = sizes[k % sizes.len()].min(x.len() - at);
            out.extend(stream.push(&x[at..at + n]).unwrap());
            at += n;
            k += 1;
        }
        out.extend(stream.finish().unwrap());
        out
    }

    #[test]
    fn a_stream_gives_what_the_whole_recording_gives() {
        for rate in [44_100u32, 48_000] {
            let x = tone(300.0, rate, 2.37);
            let whole = to_16k(x.clone(), rate).unwrap();
            for sizes in [&[480][..], &[1, 7, 4_410, 333][..], &[100_000][..]] {
                let got = streamed(&x, rate, sizes);
                assert_eq!(got.len(), whole.len(), "{rate} Hz, blocks {sizes:?}");
                let worst = got
                    .iter()
                    .zip(&whole)
                    .map(|(a, b)| (a - b).abs())
                    .fold(0.0f32, f32::max);
                assert!(
                    worst < 1e-4,
                    "{rate} Hz, blocks {sizes:?}: worst difference {worst}"
                );
            }
        }
    }

    #[test]
    fn a_stream_at_16_khz_is_untouched() {
        let x = tone(300.0, 16_000, 0.5);
        assert_eq!(streamed(&x, 16_000, &[333]), x);
    }

    #[test]
    fn nothing_in_gives_nothing_out() {
        assert!(streamed(&[], 48_000, &[10]).is_empty());
    }

    #[test]
    fn sixteen_khz_passes_through() {
        let x = tone(300.0, 16_000, 0.1);
        assert_eq!(to_16k(x.clone(), 16_000).unwrap(), x);
    }

    #[test]
    fn common_microphone_rates_give_the_right_length_and_level() {
        for rate in [44_100u32, 48_000, 32_000, 96_000, 8_000] {
            let out = to_16k(tone(440.0, rate, 2.0), rate).unwrap();
            let wanted = 32_000i64;
            assert!(
                (out.len() as i64 - wanted).abs() <= 4,
                "{rate}: {} samples",
                out.len()
            );
            // A 0.5-amplitude sine has an RMS of 0.354; the middle must keep it.
            let middle = rms(&out[4_000..out.len() - 4_000]);
            assert!((middle - 0.354).abs() < 0.02, "{rate}: rms {middle}");
        }
    }

    #[test]
    fn content_above_the_new_nyquist_is_removed() {
        // 12 kHz is above 8 kHz, the limit at 16 kHz, so it must not fold back as a loud alias.
        let out = to_16k(tone(12_000.0, 48_000, 1.0), 48_000).unwrap();
        assert!(rms(&out[2_000..out.len() - 2_000]) < 0.02);
    }

    #[test]
    fn empty_input_is_fine() {
        assert!(to_16k(Vec::new(), 48_000).unwrap().is_empty());
    }
}
