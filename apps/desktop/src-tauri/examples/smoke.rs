//! Backend smoke test: the whole decode pipeline, without a microphone.
//!
//! Runs raw PCM through resampling, VAD endpointing and streaming decode — the
//! same path a live session takes, minus `cpal`. Capture itself is covered by
//! `capture_probe`, which needs real hardware.
//!
//! ```text
//! espeak-ng -w /tmp/s.wav "hello there"
//! ffmpeg -i /tmp/s.wav -ac 1 -ar 16000 -f f32le /tmp/s.f32
//! cargo run --example smoke -- ~/.local/share/com.gyanendra.whisper/models/nemotron-en-int4 /tmp/s.f32
//! ```

use std::{env, fs, time::Instant};

use desktop_lib::audio::{Endpoint, Endpointer, VadConfig};
use parakeet_rs::Nemotron;

/// Matches the block size the capture pipeline emits, so the streaming decode
/// here sees the same chunking a live session does.
const CHUNK: usize = 512;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = env::args().skip(1);
    let model_dir = args.next().ok_or("usage: smoke <model-dir> <pcm-f32le>")?;
    let pcm_path = args.next().ok_or("usage: smoke <model-dir> <pcm-f32le>")?;

    let bytes = fs::read(&pcm_path)?;
    if bytes.len() % 4 != 0 {
        return Err("PCM file is not a whole number of f32 samples".into());
    }
    let samples: Vec<f32> = bytes
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    println!(
        "audio     {:.2}s ({} samples @ 16 kHz)",
        samples.len() as f32 / 16_000.0,
        samples.len()
    );

    let loading = Instant::now();
    let mut model = Nemotron::from_pretrained(&model_dir, None)?;
    let mut endpointer = Endpointer::new(VadConfig::default())?;
    println!("loaded    {:?} ({:?})", loading.elapsed(), model.mode());

    // Streaming decode, chunk by chunk, exactly as the worker thread does.
    let decoding = Instant::now();
    let mut text = String::new();
    let mut spoke_at = None;
    let mut ended_at = None;
    for (i, chunk) in samples.chunks(CHUNK).enumerate() {
        match endpointer.push(chunk) {
            Endpoint::Speaking if spoke_at.is_none() => {
                spoke_at = Some(i * CHUNK);
            }
            Endpoint::Finished if ended_at.is_none() => {
                ended_at = Some(i * CHUNK);
            }
            _ => {}
        }
        text.push_str(&model.transcribe_chunk(chunk)?);
    }
    let elapsed = decoding.elapsed();

    let at = |s: Option<usize>| match s {
        Some(n) => format!("{:.2}s", n as f32 / 16_000.0),
        None => "never".into(),
    };
    println!("speech    detected at {}", at(spoke_at));
    println!("endpoint  {}", at(ended_at));
    println!(
        "decoded   {elapsed:?} ({:.1}x realtime)",
        (samples.len() as f32 / 16_000.0) / elapsed.as_secs_f32()
    );
    println!("\n{}\n", text.trim());

    if text.trim().is_empty() {
        return Err("model returned an empty transcript".into());
    }
    if spoke_at.is_none() {
        return Err("VAD never detected speech in a file that transcribed".into());
    }
    Ok(())
}
