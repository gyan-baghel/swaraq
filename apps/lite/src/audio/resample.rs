//! Sample-rate conversion to the 16 kHz TinyASR expects.
//!
//! Whole recordings are converted in one call with rubato's FFT resampler: the ratio is fixed, so
//! it is both fast and high quality. Converting a stream while it is still being recorded (live
//! mode, M3) will need a chunked variant; this is the on-release path.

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
