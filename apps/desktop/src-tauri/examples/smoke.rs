//! Backend smoke test: load a model from disk and transcribe raw PCM.
//!
//! Exercises the same path the `transcribe` command takes — little-endian f32
//! bytes decoded into samples, then handed to parakeet-rs — without needing a
//! window, a microphone, or the IPC layer.
//!
//! ```text
//! espeak-ng -w /tmp/s.wav "hello there"
//! ffmpeg -i /tmp/s.wav -ac 1 -ar 16000 -f f32le /tmp/s.f32
//! cargo run --example smoke -- ~/.local/share/com.gyanendra.whisper/models/nemotron-en-int4 /tmp/s.f32
//! ```

use std::{env, fs, time::Instant};

use parakeet_rs::Nemotron;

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
        "audio    {:.2}s ({} samples @ 16 kHz)",
        samples.len() as f32 / 16_000.0,
        samples.len()
    );

    let loading = Instant::now();
    let mut model = Nemotron::from_pretrained(&model_dir, None)?;
    println!("loaded   {:?} ({:?})", loading.elapsed(), model.mode());

    let decoding = Instant::now();
    let text = model.transcribe_audio(&samples)?;
    let elapsed = decoding.elapsed();
    println!("decoded  {elapsed:?}");
    println!("\n{text}\n");

    if text.trim().is_empty() {
        return Err("model returned an empty transcript".into());
    }
    Ok(())
}
