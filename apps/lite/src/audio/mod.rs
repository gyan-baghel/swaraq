//! Audio in and out: reading and writing recordings, capturing from the microphone, and
//! resampling to the 16 kHz mono that TinyASR expects.

pub mod capture;
pub mod resample;

use crate::asr::engine::SAMPLE_RATE;
use crate::error::{Error, Result};
use std::path::Path;

/// Read a WAV file as 16 kHz mono `f32`. Several channels are averaged and other sample rates are
/// resampled.
pub fn read_wav(path: &Path) -> Result<Vec<f32>> {
    let fail = |reason: String| Error::Audio {
        path: path.to_path_buf(),
        reason,
    };
    let mut reader = hound::WavReader::open(path).map_err(|e| fail(e.to_string()))?;
    let spec = reader.spec();
    let channels = usize::from(spec.channels.max(1));

    let interleaved: Vec<f32> = match (spec.sample_format, spec.bits_per_sample) {
        (hound::SampleFormat::Float, 32) => reader
            .samples::<f32>()
            .collect::<std::result::Result<_, _>>()
            .map_err(|e| fail(e.to_string()))?,
        (hound::SampleFormat::Int, bits @ (8 | 16 | 24 | 32)) => {
            let scale = 1.0 / (1u64 << (bits - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 * scale))
                .collect::<std::result::Result<_, _>>()
                .map_err(|e| fail(e.to_string()))?
        }
        (format, bits) => return Err(fail(format!("unsupported sample format {format:?}/{bits}"))),
    };

    resample::to_16k(downmix(&interleaved, channels), spec.sample_rate)
}

/// Write 16 kHz mono samples as a 16-bit PCM WAV file, for keeping what the microphone heard.
pub fn write_wav(path: &Path, samples: &[f32]) -> Result<()> {
    let fail = |reason: String| Error::Audio {
        path: path.to_path_buf(),
        reason,
    };
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: SAMPLE_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| fail(e.to_string()))?;
    for &x in samples {
        let v = (x.clamp(-1.0, 1.0) * 32_767.0).round() as i16;
        writer.write_sample(v).map_err(|e| fail(e.to_string()))?;
    }
    writer.finalize().map_err(|e| fail(e.to_string()))
}

pub(crate) fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels == 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks_exact(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: &Path, rate: u32, channels: u16, samples: &[i16]) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for s in samples {
            w.write_sample(*s).unwrap();
        }
        w.finalize().unwrap();
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("vanuku-dictate-{name}-{}.wav", std::process::id()))
    }

    #[test]
    fn reads_16k_mono_and_scales_to_unit_range() {
        let path = tmp("mono");
        write(&path, 16_000, 1, &[0, 16_384, -32_768]);
        let samples = read_wav(&path).unwrap();
        assert_eq!(samples, vec![0.0, 0.5, -1.0]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn stereo_is_averaged() {
        let path = tmp("stereo");
        write(&path, 16_000, 2, &[16_384, 0, -16_384, -16_384]);
        let samples = read_wav(&path).unwrap();
        assert_eq!(samples, vec![0.25, -0.5]);
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn other_sample_rates_are_resampled_to_16k() {
        let path = tmp("rate");
        // One second of a 440 Hz tone at 48 kHz.
        let tone: Vec<i16> = (0..48_000)
            .map(|n| ((n as f32 * 440.0 * std::f32::consts::TAU / 48_000.0).sin() * 8_000.0) as i16)
            .collect();
        write(&path, 48_000, 1, &tone);
        let samples = read_wav(&path).unwrap();
        assert!(
            (samples.len() as i64 - 16_000).abs() <= 2,
            "{}",
            samples.len()
        );
        let peak = samples.iter().fold(0f32, |m, x| m.max(x.abs()));
        assert!((0.2..0.3).contains(&peak), "peak {peak}");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn written_wavs_read_back() {
        let path = tmp("roundtrip");
        let original = vec![0.0, 0.5, -0.5, 1.0, -1.0, 2.0];
        write_wav(&path, &original).unwrap();
        let back = read_wav(&path).unwrap();
        // Out-of-range samples are clamped; the rest survive 16-bit rounding.
        let expected = [0.0, 0.5, -0.5, 1.0, -1.0, 1.0];
        assert_eq!(back.len(), expected.len());
        for (a, b) in back.iter().zip(expected) {
            assert!((a - b).abs() < 1e-3, "{a} vs {b}");
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_missing_file_is_an_error_not_a_panic() {
        assert!(read_wav(Path::new("/nonexistent/none.wav")).is_err());
    }
}
