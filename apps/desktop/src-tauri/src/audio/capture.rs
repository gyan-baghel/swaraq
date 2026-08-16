//! Microphone capture via `cpal` — ALSA/PulseAudio, WASAPI and CoreAudio.
//!
//! This replaces capturing in the webview. Doing it natively means no
//! `getUserMedia`, no WebKitGTK permission signal to answer, and recording that
//! keeps working while the window is hidden — which a tray-resident dictation
//! tool needs.
//!
//! `cpal::Stream` is `!Send` on some platforms, so it is owned by a dedicated
//! thread and driven by commands. Callers never touch it directly.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

use super::resample::{downmix, rms, FrameResampler};

/// A block of 16 kHz mono audio, plus its input level for metering.
pub struct Block {
    pub samples: Vec<f32>,
    pub rms: f32,
}

/// Where captured audio goes. Called on the audio thread, so it must not block.
pub type Sink = Box<dyn FnMut(Block) + Send>;

enum Command {
    Start { device: Option<String>, sink: Sink },
    Stop,
    Shutdown,
}

/// Handle to the capture thread.
pub struct Capture {
    tx: Sender<Command>,
}

impl Capture {
    /// Spawn the capture thread. Cheap — no device is opened until `start`.
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("audio-capture".into())
            .spawn(move || run(rx))
            .expect("could not spawn the audio capture thread");
        Self { tx }
    }

    /// Begin capturing. `device` is a device name; `None` uses the default.
    pub fn start(&self, device: Option<String>, sink: Sink) -> Result<(), String> {
        self.tx
            .send(Command::Start { device, sink })
            .map_err(|_| "audio capture thread is gone".to_string())
    }

    pub fn stop(&self) {
        let _ = self.tx.send(Command::Stop);
    }
}

impl Default for Capture {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.tx.send(Command::Shutdown);
    }
}

/// Resampling and delivery, shared between the audio callback and the command
/// loop.
///
/// It has to be shared because stopping must **flush** the resampler: it holds
/// up to a block of audio internally, and that block is the end of the last
/// word. Dropping the stream without flushing silently truncates every
/// utterance.
struct Pipeline {
    resampler: FrameResampler,
    sink: Sink,
    channels: u16,
}

impl Pipeline {
    fn push(&mut self, input: &[f32]) {
        let mono = downmix(input, self.channels);
        let level = rms(&mono);
        let sink = &mut self.sink;
        self.resampler.push(&mono, &mut |block| {
            sink(Block {
                samples: block.to_vec(),
                rms: level,
            });
        });
    }

    fn flush(&mut self) {
        let sink = &mut self.sink;
        self.resampler.flush(&mut |block| {
            sink(Block {
                samples: block.to_vec(),
                rms: 0.0,
            });
        });
    }
}

/// A live capture: the stream plus the pipeline it feeds.
struct Active {
    _stream: cpal::Stream,
    pipeline: Arc<Mutex<Pipeline>>,
}

impl Active {
    /// Flush the tail, then release the device.
    fn finish(self) {
        // Drop the stream first so no further callbacks contend for the lock,
        // then flush what the resampler is still holding.
        drop(self._stream);
        if let Ok(mut pipeline) = self.pipeline.lock() {
            pipeline.flush();
        }
    }
}

/// Owns the live `cpal::Stream` and services commands.
fn run(rx: Receiver<Command>) {
    let mut active: Option<Active> = None;

    while let Ok(command) = rx.recv() {
        match command {
            Command::Start { device, sink } => {
                if let Some(previous) = active.take() {
                    previous.finish();
                }
                match open(device, sink) {
                    Ok(started) => active = Some(started),
                    Err(e) => eprintln!("whisper: could not start capture: {e}"),
                }
            }
            Command::Stop => {
                if let Some(current) = active.take() {
                    current.finish();
                }
            }
            Command::Shutdown => break,
        }
    }
    if let Some(current) = active.take() {
        current.finish();
    }
}

fn open(device_name: Option<String>, sink: Sink) -> Result<Active, String> {
    let host = cpal::default_host();
    let device = match device_name {
        Some(wanted) => host
            .input_devices()
            .map_err(|e| format!("cannot enumerate input devices: {e}"))?
            .find(|d| name_of(d).as_deref() == Some(wanted.as_str()))
            .ok_or_else(|| format!("microphone '{wanted}' is not available"))?,
        None => host
            .default_input_device()
            .ok_or_else(|| "no default microphone".to_string())?,
    };

    // Use whatever the device natively runs at and convert afterwards.
    // Requesting 16 kHz directly fails on plenty of hardware.
    let config = device
        .default_input_config()
        .map_err(|e| format!("no usable input config: {e}"))?;
    let sample_rate = config.sample_rate();
    let channels = config.channels();
    let sample_format = config.sample_format();
    let stream_config: cpal::StreamConfig = config.config();

    let resampler = FrameResampler::new(sample_rate)?;
    if !resampler.is_passthrough() {
        eprintln!("whisper: capturing at {sample_rate} Hz, resampling to 16 kHz");
    }

    let pipeline = Arc::new(Mutex::new(Pipeline {
        resampler,
        sink,
        channels,
    }));

    // Runs on the audio thread. The lock is uncontended in practice — only
    // stopping takes it, once — and correctness beats lock-freedom here.
    let callback_pipeline = Arc::clone(&pipeline);
    let process = move |input: &[f32]| {
        if let Ok(mut p) = callback_pipeline.lock() {
            p.push(input);
        }
    };

    let on_error = |e| eprintln!("whisper: audio stream error: {e}");

    // Integer formats are widened to f32 rather than rejected: WASAPI and some
    // ALSA devices only offer i16.
    let stream = match sample_format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            stream_config,
            move |data: &[f32], _| process(data),
            on_error,
            None,
        ),
        cpal::SampleFormat::I16 => device.build_input_stream(
            stream_config,
            move |data: &[i16], _| {
                let widened: Vec<f32> = data.iter().map(|s| *s as f32 / i16::MAX as f32).collect();
                process(&widened);
            },
            on_error,
            None,
        ),
        cpal::SampleFormat::U16 => device.build_input_stream(
            stream_config,
            move |data: &[u16], _| {
                let widened: Vec<f32> = data
                    .iter()
                    .map(|s| (*s as f32 / u16::MAX as f32) * 2.0 - 1.0)
                    .collect();
                process(&widened);
            },
            on_error,
            None,
        ),
        other => return Err(format!("unsupported sample format {other:?}")),
    }
    .map_err(|e| format!("could not open the microphone: {e}"))?;

    stream
        .play()
        .map_err(|e| format!("could not start the microphone: {e}"))?;
    Ok(Active {
        _stream: stream,
        pipeline,
    })
}

/// A device's human-readable name.
///
/// cpal 0.18 replaced `Device::name()` with a `DeviceDescription`, so this
/// keeps the awkwardness in one place.
fn name_of(device: &cpal::Device) -> Option<String> {
    device.description().ok().map(|d| d.name().to_string())
}

/// Names of available input devices, for the settings picker.
pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let mut names: Vec<String> = host
        .input_devices()
        .map(|devices| devices.filter_map(|d| name_of(&d)).collect())
        .unwrap_or_default();
    names.sort();
    names.dedup();
    names
}
