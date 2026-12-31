//! Microphone capture with cpal.
//!
//! The device's own format and rate are used as they are; each callback downmixes to mono `f32`
//! and appends to one buffer. Resampling to 16 kHz happens afterwards, off the audio thread
//! ([`super::resample`]), so the callback does nothing but copy.
//!
//! The buffer is capped. A recording that reaches the cap stops growing and counts what it
//! dropped, so a forgotten stream cannot use unbounded memory.

use crate::error::{Error, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, SizedSample};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Default ceiling on one recording.
pub const DEFAULT_MAX_SECONDS: u32 = 120;

/// One input device, as listed to the user.
#[derive(Debug, Clone)]
pub struct InputDevice {
    /// Stable identifier, accepted by `--device`.
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

pub fn input_devices() -> Result<Vec<InputDevice>> {
    let host = cpal::default_host();
    let default = host
        .default_input_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    let devices = host.input_devices().map_err(capture_error)?;
    Ok(devices
        .filter_map(|d| {
            let id = d.id().ok()?.to_string();
            let name = d
                .description()
                .map(|x| x.name().to_string())
                .unwrap_or_else(|_| id.clone());
            Some(InputDevice {
                is_default: default.as_deref() == Some(id.as_str()),
                id,
                name,
            })
        })
        .collect())
}

fn capture_error(e: cpal::Error) -> Error {
    Error::Capture(e.to_string())
}

/// State shared with the audio callback.
struct Shared {
    buffer: Mutex<Vec<f32>>,
    max_samples: usize,
    /// Samples already handed out by `drain`; they count against the cap. Changed only while the
    /// buffer lock is held.
    taken: AtomicUsize,
    dropped: AtomicU64,
    /// Set just before `play()`, so `first_audio` measures from the moment recording was asked for.
    played: OnceLock<Instant>,
    first_audio: OnceLock<Duration>,
    errors: Mutex<Vec<String>>,
}

/// A running capture. Dropping it stops the stream.
pub struct Capture {
    stream: cpal::Stream,
    shared: Arc<Shared>,
    rate: u32,
    device: String,
    open_time: Duration,
}

/// What a finished capture produced.
#[derive(Debug)]
pub struct Recording {
    /// Mono samples at `sample_rate`.
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub device: String,
    /// Samples that did not fit under the cap.
    pub dropped_samples: u64,
    /// Time to open the device and build the stream.
    pub open_time: Duration,
    /// Time from `play()` to the first block of audio: how much speech a fast talker could lose.
    pub first_audio: Option<Duration>,
    /// Stream errors reported while recording, such as an overrun or a disconnected device.
    pub errors: Vec<String>,
}

impl Capture {
    /// Open `device` (by id from [`input_devices`]) or the default input and start recording.
    pub fn start(device: Option<&str>, max_seconds: u32) -> Result<Self> {
        let opened = Instant::now();
        let host = cpal::default_host();
        let device = match device {
            Some(id) => {
                let id = id.parse().map_err(|_| {
                    Error::Capture(format!(
                        "`{id}` is not a device id; see `vanuku-dictate devices`"
                    ))
                })?;
                host.device_by_id(&id).ok_or_else(|| {
                    Error::Capture(format!(
                        "no input device `{id}`; see `vanuku-dictate devices`"
                    ))
                })?
            }
            None => host.default_input_device().ok_or_else(|| {
                Error::Capture("no microphone found: no default input device".into())
            })?,
        };
        let name = device
            .description()
            .map(|d| d.name().to_string())
            .or_else(|_| device.id().map(|i| i.to_string()))
            .unwrap_or_else(|_| "unknown device".into());
        let config = device.default_input_config().map_err(capture_error)?;
        let rate = config.sample_rate();
        let channels = usize::from(config.channels()).max(1);

        let shared = Arc::new(Shared {
            buffer: Mutex::new(Vec::with_capacity(rate as usize * max_seconds as usize)),
            max_samples: rate as usize * max_seconds as usize,
            taken: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
            played: OnceLock::new(),
            first_audio: OnceLock::new(),
            errors: Mutex::new(Vec::new()),
        });

        let on_error = {
            let shared = shared.clone();
            move |e: cpal::Error| {
                if let Ok(mut errors) = shared.errors.lock() {
                    errors.push(e.to_string());
                }
            }
        };

        macro_rules! build {
            ($t:ty) => {{
                let shared = shared.clone();
                device.build_input_stream(
                    config.clone().into(),
                    move |data: &[$t], _: &_| push(&shared, data, channels),
                    on_error,
                    None,
                )
            }};
        }
        let stream = match config.sample_format() {
            SampleFormat::F32 => build!(f32),
            SampleFormat::I16 => build!(i16),
            SampleFormat::I32 => build!(i32),
            SampleFormat::I8 => build!(i8),
            other => {
                return Err(Error::Capture(format!(
                    "unsupported microphone sample format `{other}`"
                )));
            }
        }
        .map_err(capture_error)?;
        let open_time = opened.elapsed();

        let _ = shared.played.set(Instant::now());
        stream.play().map_err(capture_error)?;

        Ok(Self {
            stream,
            shared,
            rate,
            device: name,
            open_time,
        })
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    /// Seconds recorded so far, including audio already taken with [`Capture::drain`].
    pub fn elapsed_audio(&self) -> f32 {
        let n = self
            .shared
            .buffer
            .lock()
            .map_or(0, |b| self.shared.taken.load(Ordering::Relaxed) + b.len());
        n as f32 / self.rate as f32
    }

    /// Take the audio recorded since the last call (at the device's rate), for live mode. The
    /// `max_seconds` cap still counts everything taken, and [`Capture::stop`] then returns only what
    /// was not taken.
    pub fn drain(&self) -> Vec<f32> {
        take_new(&self.shared)
    }

    /// Whether the cap was reached, so the rest of the speech was not recorded.
    pub fn dropped_samples(&self) -> u64 {
        self.shared.dropped.load(Ordering::Relaxed)
    }

    /// Stop and return what was heard.
    pub fn stop(self) -> Recording {
        let Self {
            stream,
            shared,
            rate,
            device,
            open_time,
        } = self;
        drop(stream);
        let samples = shared
            .buffer
            .lock()
            .map(|mut b| std::mem::take(&mut *b))
            .unwrap_or_default();
        let errors = shared.errors.lock().map(|e| e.clone()).unwrap_or_default();
        Recording {
            samples,
            sample_rate: rate,
            device,
            dropped_samples: shared.dropped.load(Ordering::Relaxed),
            open_time,
            first_audio: shared.first_audio.get().copied(),
            errors,
        }
    }
}

fn take_new(shared: &Shared) -> Vec<f32> {
    let Ok(mut buffer) = shared.buffer.lock() else {
        return Vec::new();
    };
    let new = std::mem::take(&mut *buffer);
    shared.taken.fetch_add(new.len(), Ordering::Relaxed);
    new
}

/// The audio callback: downmix to mono and append, up to the cap.
fn push<T>(shared: &Shared, data: &[T], channels: usize)
where
    T: SizedSample,
    f32: cpal::FromSample<T>,
{
    if let Some(played) = shared.played.get() {
        shared.first_audio.get_or_init(|| played.elapsed());
    }
    let Ok(mut buffer) = shared.buffer.lock() else {
        return;
    };
    let used = shared.taken.load(Ordering::Relaxed) + buffer.len();
    let room = shared.max_samples.saturating_sub(used);
    let frames = data.len() / channels;
    let take = frames.min(room);
    for frame in data.chunks_exact(channels).take(take) {
        let sum: f32 = frame.iter().map(|s| s.to_sample::<f32>()).sum();
        buffer.push(sum / channels as f32);
    }
    if take < frames {
        shared
            .dropped
            .fetch_add((frames - take) as u64, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shared(max: usize) -> Shared {
        Shared {
            buffer: Mutex::new(Vec::new()),
            max_samples: max,
            taken: AtomicUsize::new(0),
            dropped: AtomicU64::new(0),
            played: OnceLock::from(Instant::now()),
            first_audio: OnceLock::new(),
            errors: Mutex::new(Vec::new()),
        }
    }

    #[test]
    fn stereo_frames_are_averaged_to_mono() {
        let s = shared(100);
        push(&s, &[0.5f32, -0.5, 1.0, 0.0], 2);
        assert_eq!(*s.buffer.lock().unwrap(), vec![0.0, 0.5]);
        assert!(s.first_audio.get().is_some());
    }

    #[test]
    fn integer_samples_are_scaled() {
        let s = shared(100);
        push(&s, &[16_384i16, -32_768], 1);
        assert_eq!(*s.buffer.lock().unwrap(), vec![0.5, -1.0]);
    }

    #[test]
    fn the_cap_stops_growth_and_counts_what_was_dropped() {
        let s = shared(3);
        push(&s, &[0.1f32, 0.2, 0.3, 0.4, 0.5], 1);
        push(&s, &[0.6f32, 0.7], 1);
        assert_eq!(s.buffer.lock().unwrap().len(), 3);
        assert_eq!(s.dropped.load(Ordering::Relaxed), 4);
    }

    #[test]
    fn audio_taken_still_counts_against_the_cap() {
        let s = shared(4);
        push(&s, &[0.1f32, 0.2, 0.3], 1);
        assert_eq!(take_new(&s), vec![0.1, 0.2, 0.3]);
        assert!(take_new(&s).is_empty());
        push(&s, &[0.4f32, 0.5, 0.6], 1);
        assert_eq!(s.buffer.lock().unwrap().len(), 1);
        assert_eq!(s.dropped.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_partial_trailing_frame_is_ignored() {
        let s = shared(100);
        push(&s, &[0.2f32, 0.4, 0.9], 2);
        assert_eq!(s.buffer.lock().unwrap().len(), 1);
    }
}
