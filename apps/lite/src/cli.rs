//! The command line. Each stage of the app can be run and debugged alone through it; this is how
//! M0 is tested. The long-running daemon (`run`) arrives with M2.

use crate::asr::catalog::{self, Pack};
use crate::asr::engine::{Engine, SAMPLE_RATE};
use crate::asr::fetch::HttpFetcher;
use crate::asr::install;
use crate::asr::source::{DiskSource, ModelSource};
use crate::audio::capture::{self, Capture};
use crate::error::{Error, Result};
use crate::{audio, paths};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const DEFAULT_PACK: &str = "hi-mr-ur";
const DEFAULT_LANGUAGE: &str = "hi";

const HELP: &str = "\
swaraq-lite: offline dictation for Hindi, Marathi and Urdu

USAGE:
    swaraq-lite models [list]                 List language packs and whether they are installed
    swaraq-lite models install [PACK]         Download, verify and install a pack (default: hi-mr-ur)
    swaraq-lite models remove PACK            Delete an installed pack
    swaraq-lite transcribe FILE [OPTIONS]     Print the text of a WAV recording
    swaraq-lite bench FILE [OPTIONS]          Report load time, real-time factor and memory
    swaraq-lite devices                       List microphones
    swaraq-lite record [OPTIONS]              Record from the microphone until Enter, then transcribe

    swaraq-lite setup [--yes] [--autostart|--no-autostart]
                                              One-time setup: settings, model, desktop entry, permissions
    swaraq-lite run [--language CODE]         Run the dictation daemon: hold the shortcut, speak, release
    swaraq-lite start                         Run the daemon in the background and give the terminal back (Linux)
    swaraq-lite stop                          End the running daemon (Linux)
    swaraq-lite autostart on|off              Start the daemon at login, or stop doing so (Linux)
    swaraq-lite insert-test [TEXT]            Paste a sample sentence after a countdown, to test insertion
    swaraq-lite doctor                        Check that everything dictation needs is in place

OPTIONS (record only):
    --device ID          Microphone to use, from `devices` (default: the system default)
    --save FILE          Also keep the recording as a 16 kHz mono WAV
    --max-seconds N      Stop automatically after N seconds (default: 120)

OPTIONS (transcribe, bench, record):
    --pack PACK          Language pack to use (default: hi-mr-ur)
    --language CODE      Language inside the pack: hi, mr or ur (default: hi)
    --incremental        Decode while the audio arrives and report what was ready at the end
    --chunk-ms MS        Chunk size for --incremental (default: 20)

    -h, --help           Show this help
    -V, --version        Show the version

Files are stored in $SWARAQ_LITE_DATA, or the platform's data directory when that is unset.
";

pub fn run(args: Vec<String>) -> ExitCode {
    crate::logging::init();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage(message)) => {
            eprintln!("error: {message}\n\nRun `swaraq-lite --help` for usage.");
            ExitCode::from(2)
        }
        Err(Failure::Error(e)) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

enum Failure {
    Usage(String),
    Error(Error),
}

impl From<Error> for Failure {
    fn from(e: Error) -> Self {
        Failure::Error(e)
    }
}

fn usage(message: impl Into<String>) -> Failure {
    Failure::Usage(message.into())
}

fn dispatch(args: &[String]) -> std::result::Result<(), Failure> {
    let rest = || args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str) {
        None | Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("-V" | "--version") => {
            println!("swaraq-lite {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("models") => models(rest()),
        Some("transcribe") => transcribe(rest(), false),
        Some("bench") => transcribe(rest(), true),
        Some("devices") => devices(),
        Some("run" | "setup" | "doctor" | "insert-test" | "stop" | "start" | "autostart") => {
            daemon_command(args)
        }
        Some("record") => record(rest()),
        Some(other) => Err(usage(format!("unknown command `{other}`"))),
    }
}

fn pack_named(id: &str) -> Result<&'static Pack> {
    catalog::find(id).ok_or_else(|| Error::UnknownPack(id.to_string()))
}

/// Download and install a pack, drawing progress on stderr.
pub(crate) fn install_pack(dir: &std::path::Path, pack: &'static Pack) -> Result<PathBuf> {
    eprintln!(
        "Installing {} ({}) from Hugging Face…",
        pack.id,
        mib(pack.download_bytes())
    );
    // Redraw only when the line would change, so a fast link does not flood the terminal.
    let mut last_line = String::new();
    let result = install::install(dir, pack, &HttpFetcher, &mut |p| {
        let total = p.total.map_or(String::new(), |t| format!(" / {}", mib(t)));
        let line = format!(
            "  [{}/{}] {}: {}{}",
            p.index,
            p.count,
            p.file,
            mib(p.received),
            total
        );
        if line != last_line {
            eprint!("\r{line}   ");
            let _ = std::io::stderr().flush();
            last_line = line;
        }
    });
    eprintln!();
    result
}

pub(crate) fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

// ---------------------------------------------------------------- models

fn models(args: &[String]) -> std::result::Result<(), Failure> {
    let dir = paths::models_dir()?;
    match args.first().map(String::as_str) {
        None | Some("list") => {
            for pack in catalog::PACKS {
                let state = if install::is_installed(&dir, pack) {
                    "installed"
                } else {
                    "not installed"
                };
                let languages: Vec<_> = pack
                    .languages
                    .iter()
                    .map(|(name, code)| format!("{name} ({code})"))
                    .collect();
                println!(
                    "{:<10} {:<14} download {:<10} {}",
                    pack.id,
                    state,
                    mib(pack.download_bytes()),
                    languages.join(", ")
                );
            }
            Ok(())
        }
        Some("install") => {
            let pack = pack_named(args.get(1).map_or(DEFAULT_PACK, String::as_str))?;
            if install::is_installed(&dir, pack) {
                println!("{} is already installed.", pack.id);
                return Ok(());
            }
            let target = install_pack(&dir, pack)?;
            println!("Installed {} in {}", pack.id, target.display());
            Ok(())
        }
        Some("remove") => {
            let id = args
                .get(1)
                .ok_or_else(|| usage("`models remove` needs a pack name"))?;
            let pack = pack_named(id)?;
            install::remove(&dir, pack)?;
            println!("Removed {}.", pack.id);
            Ok(())
        }
        Some(other) => Err(usage(format!("unknown `models` command `{other}`"))),
    }
}

// ----------------------------------------------------- transcribe, bench

#[derive(PartialEq)]
enum Input {
    /// `transcribe` and `bench`: a recording on disk.
    File,
    /// `record`: the microphone.
    Microphone,
}

struct Options {
    file: Option<PathBuf>,
    pack: String,
    language: String,
    incremental: bool,
    chunk_ms: usize,
    device: Option<String>,
    save: Option<PathBuf>,
    max_seconds: u32,
}

fn parse_options(args: &[String], input: Input) -> std::result::Result<Options, Failure> {
    let mut options = Options {
        file: None,
        pack: DEFAULT_PACK.into(),
        language: DEFAULT_LANGUAGE.into(),
        incremental: false,
        chunk_ms: 20,
        device: None,
        save: None,
        max_seconds: capture::DEFAULT_MAX_SECONDS,
    };
    let mic_only = |flag: &str| -> std::result::Result<(), Failure> {
        if input == Input::Microphone {
            Ok(())
        } else {
            Err(usage(format!("`{flag}` only applies to `record`")))
        }
    };
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        i += 1;
        // The value of an option is the argument after it.
        let mut value = |name: &str| -> std::result::Result<String, Failure> {
            let v = args
                .get(i)
                .cloned()
                .ok_or_else(|| usage(format!("`{name}` needs a value")))?;
            i += 1;
            Ok(v)
        };
        match arg {
            "--pack" => options.pack = value("--pack")?,
            "--language" => options.language = value("--language")?,
            "--chunk-ms" => {
                options.chunk_ms = value("--chunk-ms")?
                    .parse::<usize>()
                    .ok()
                    .filter(|ms| *ms > 0)
                    .ok_or_else(|| usage("`--chunk-ms` must be a positive number"))?;
            }
            "--incremental" => options.incremental = true,
            "--device" => {
                mic_only("--device")?;
                options.device = Some(value("--device")?);
            }
            "--save" => {
                mic_only("--save")?;
                options.save = Some(PathBuf::from(value("--save")?));
            }
            "--max-seconds" => {
                mic_only("--max-seconds")?;
                options.max_seconds = value("--max-seconds")?
                    .parse::<u32>()
                    .ok()
                    .filter(|s| (1..=3600).contains(s))
                    .ok_or_else(|| usage("`--max-seconds` must be between 1 and 3600"))?;
            }
            flag if flag.starts_with('-') => return Err(usage(format!("unknown option `{flag}`"))),
            path if input == Input::File && options.file.is_none() => {
                options.file = Some(PathBuf::from(path));
            }
            extra => return Err(usage(format!("unexpected argument `{extra}`"))),
        }
    }
    if input == Input::File && options.file.is_none() {
        return Err(usage("a recording is needed: FILE"));
    }
    Ok(options)
}

fn transcribe(args: &[String], bench: bool) -> std::result::Result<(), Failure> {
    let options = parse_options(args, Input::File)?;
    let pack = pack_named(&options.pack)?;
    let path = options.file.clone().unwrap_or_default();
    let samples = audio::read_wav(&path)?;
    decode(&options, pack, &samples, bench, None)
}

fn devices() -> std::result::Result<(), Failure> {
    let devices = capture::input_devices()?;
    if devices.is_empty() {
        println!("No microphones found.");
    }
    for d in devices {
        println!(
            "{}{}  {}",
            d.id,
            if d.is_default { " (default)" } else { "" },
            d.name
        );
    }
    Ok(())
}

fn record(args: &[String]) -> std::result::Result<(), Failure> {
    let options = parse_options(args, Input::Microphone)?;
    let pack = pack_named(&options.pack)?;
    // Fail before the microphone opens if the model is missing.
    let input = DiskSource::new(paths::models_dir()?).open(pack.id)?;

    // The microphone opens first and keeps recording while the model loads, which is how the
    // daemon will behave after an idle unload: nothing said at the start is lost.
    let capture = Capture::start(options.device.as_deref(), options.max_seconds)?;
    eprintln!(
        "Recording from {} ({} Hz).",
        capture.device(),
        capture.sample_rate()
    );
    let started = Instant::now();
    let engine = Engine::load(input, pack, &options.language)?;
    let load = started.elapsed();
    eprintln!(
        "Model ready after {:.2} s. Speak, then press Enter to stop.",
        load.as_secs_f64()
    );

    // Stop on Enter, or when the cap is reached.
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = std::io::stdin().read_line(&mut String::new());
        let _ = tx.send(());
    });
    let mut hit_limit = false;
    while rx
        .recv_timeout(std::time::Duration::from_millis(100))
        .is_err()
    {
        let heard = capture.elapsed_audio();
        eprint!("\r  {heard:>5.1} s ");
        if heard >= options.max_seconds as f32 {
            hit_limit = true;
            break;
        }
    }
    eprintln!();

    let recording = capture.stop();
    let mut report = vec![format!(
        "microphone      opened in {:.0} ms, first audio {} after play",
        recording.open_time.as_secs_f64() * 1000.0,
        recording
            .first_audio
            .map_or("never arrived".to_string(), |d| format!(
                "{:.0} ms",
                d.as_secs_f64() * 1000.0
            )),
    )];
    if hit_limit {
        report.push(format!(
            "note            stopped at the {} s limit (--max-seconds)",
            options.max_seconds
        ));
    }
    for e in &recording.errors {
        report.push(format!("warning         stream: {e}"));
    }
    if recording.samples.is_empty() {
        return Err(Error::Capture(
            "nothing was recorded; check the microphone is not muted (see `swaraq-lite devices`)"
                .into(),
        )
        .into());
    }
    let rate = recording.sample_rate;
    let samples = audio::resample::to_16k(recording.samples, rate)?;
    if let Some(path) = &options.save {
        audio::write_wav(path, &samples)?;
        report.push(format!("saved           {}", path.display()));
    }
    for line in report {
        eprintln!("{line}");
    }
    decode(&options, pack, &samples, false, Some(engine))
}

/// Decode `samples` and print the text, with a report on stderr for `bench` and `--incremental`.
/// `engine` is reused when the caller has already loaded one.
fn decode(
    options: &Options,
    pack: &'static Pack,
    samples: &[f32],
    bench: bool,
    engine: Option<Engine>,
) -> std::result::Result<(), Failure> {
    let seconds = samples.len() as f64 / f64::from(SAMPLE_RATE);

    let started = Instant::now();
    let engine = match engine {
        Some(engine) => engine,
        None => Engine::load(
            DiskSource::new(paths::models_dir()?).open(pack.id)?,
            pack,
            &options.language,
        )?,
    };
    let load = started.elapsed();

    let started = Instant::now();
    let (text, incremental) = if options.incremental {
        let chunk = SAMPLE_RATE as usize * options.chunk_ms / 1000;
        let result = engine.transcribe_incremental(samples, chunk)?;
        (result.text.clone(), Some(result))
    } else {
        (engine.transcribe(samples)?, None)
    };
    let decode = started.elapsed();

    if !bench {
        println!("{text}");
    }
    if bench || incremental.is_some() {
        let report = |line: String| eprintln!("{line}");
        report(format!(
            "language        {} ({})",
            engine.language(),
            pack.id
        ));
        report(format!("audio           {seconds:.2} s"));
        report(format!("load time       {:.2} s", load.as_secs_f64()));
        report(format!("decode time     {:.2} s", decode.as_secs_f64()));
        report(format!(
            "real-time factor {:.3}  (decode time / audio, lower is faster)",
            decode.as_secs_f64() / seconds.max(f64::EPSILON)
        ));
        if let Some(peak) = peak_memory_bytes() {
            report(format!("peak memory     {}", mib(peak)));
        }
        if let Some(inc) = &incremental {
            report(format!(
                "incremental     {} piece(s) ready before the end of the audio, {} after",
                inc.before_finish.len(),
                inc.after_finish.len()
            ));
            for piece in &inc.before_finish {
                report(format!(
                    "  at {:>6.2} s  {}",
                    piece.audio_pushed_s, piece.text
                ));
            }
            for piece in &inc.after_finish {
                report(format!("  after end    {}", piece.text));
            }
            report(format!(
                "tail latency    {:.2} s from the end of the audio to the last piece",
                inc.tail_latency.as_secs_f64()
            ));
        }
        if bench {
            println!("{text}");
        }
    }
    Ok(())
}

/// Peak resident memory of this process. Linux only for now.
fn peak_memory_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

#[cfg(target_os = "linux")]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    use crate::app;
    let rest = &args[1..];
    let mut language = None;
    let mut yes = false;
    let mut autostart: Option<bool> = None;
    let mut seconds = 4u64;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--language" => {
                i += 1;
                language = Some(
                    rest.get(i)
                        .ok_or_else(|| usage("`--language` needs a value"))?
                        .as_str(),
                );
            }
            "--seconds" => {
                i += 1;
                seconds = rest
                    .get(i)
                    .and_then(|v| v.parse().ok())
                    .filter(|s| (1..=60).contains(s))
                    .ok_or_else(|| usage("`--seconds` must be between 1 and 60"))?;
            }
            "--yes" | "-y" => yes = true,
            "--autostart" => autostart = Some(true),
            "--no-autostart" => autostart = Some(false),
            flag if flag.starts_with('-') => return Err(usage(format!("unknown option `{flag}`"))),
            word => words.push(word),
        }
        i += 1;
    }
    match args[0].as_str() {
        "run" if words.is_empty() => app::run(language)?,
        "setup" if words.is_empty() => app::setup(yes, autostart)?,
        "doctor" if words.is_empty() => app::doctor()?,
        "start" if words.is_empty() => app::start()?,
        "stop" if words.is_empty() => app::stop()?,
        "autostart" if words == ["on"] => app::autostart(true)?,
        "autostart" if words == ["off"] => app::autostart(false)?,
        "insert-test" if words.len() <= 1 => {
            let config = app::load_config(language)?;
            app::insert_test(&config, words.first().copied(), seconds)?;
        }
        other => return Err(usage(format!("unexpected arguments for `{other}`"))),
    }
    Ok(())
}

#[cfg(windows)]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    use crate::windows::commands;
    let rest = &args[1..];
    let mut language = None;
    let mut yes = false;
    let mut autostart: Option<bool> = None;
    let mut seconds = 4u64;
    let mut words: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        match rest[i].as_str() {
            "--language" => {
                i += 1;
                language = Some(
                    rest.get(i)
                        .ok_or_else(|| usage("`--language` needs a value"))?
                        .as_str(),
                );
            }
            "--seconds" => {
                i += 1;
                seconds = rest
                    .get(i)
                    .and_then(|v| v.parse().ok())
                    .filter(|s| (1..=60).contains(s))
                    .ok_or_else(|| usage("`--seconds` must be between 1 and 60"))?;
            }
            "--yes" | "-y" => yes = true,
            "--autostart" => autostart = Some(true),
            "--no-autostart" => autostart = Some(false),
            flag if flag.starts_with('-') => return Err(usage(format!("unknown option `{flag}`"))),
            word => words.push(word),
        }
        i += 1;
    }
    match args[0].as_str() {
        "run" if words.is_empty() => commands::run(language)?,
        "setup" if words.is_empty() => commands::setup(yes, autostart)?,
        "doctor" if words.is_empty() => commands::doctor()?,
        "insert-test" if words.len() <= 1 => {
            let config = commands::load_config(language)?;
            commands::insert_test(&config, words.first().copied(), seconds)?;
        }
        other => return Err(usage(format!("unexpected arguments for `{other}`"))),
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows)))]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    Err(Failure::Error(Error::Other(format!(
        "`{}` is only available on Linux and Windows for now (macOS is planned)",
        args[0]
    ))))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn options_have_defaults_and_accept_flags() {
        let o = parse_options(&args(&["a.wav"]), Input::File).ok().unwrap();
        assert_eq!(
            (o.pack.as_str(), o.language.as_str(), o.incremental),
            (DEFAULT_PACK, "hi", false)
        );

        let o = parse_options(
            &args(&[
                "--language",
                "mr",
                "a.wav",
                "--incremental",
                "--chunk-ms",
                "40",
            ]),
            Input::File,
        )
        .ok()
        .unwrap();
        assert_eq!(
            (o.language.as_str(), o.incremental, o.chunk_ms),
            ("mr", true, 40)
        );
        assert_eq!(o.file, Some(PathBuf::from("a.wav")));
    }

    #[test]
    fn record_options_are_parsed_and_need_no_file() {
        let o = parse_options(
            &args(&[
                "--device",
                "alsa:x",
                "--save",
                "o.wav",
                "--max-seconds",
                "30",
            ]),
            Input::Microphone,
        )
        .ok()
        .unwrap();
        assert_eq!((o.device.as_deref(), o.max_seconds), (Some("alsa:x"), 30));
        assert_eq!(o.save, Some(PathBuf::from("o.wav")));
        assert!(o.file.is_none());
    }

    #[test]
    fn bad_options_are_usage_errors() {
        for (bad, input) in [
            (args(&[]), Input::File),
            (args(&["a.wav", "b.wav"]), Input::File),
            (args(&["a.wav", "--nope"]), Input::File),
            (args(&["a.wav", "--language"]), Input::File),
            (args(&["a.wav", "--chunk-ms", "0"]), Input::File),
            // Microphone options do not apply to files, and files do not apply to the microphone.
            (args(&["a.wav", "--device", "x"]), Input::File),
            (args(&["a.wav"]), Input::Microphone),
            (args(&["--max-seconds", "0"]), Input::Microphone),
            (args(&["--max-seconds", "99999"]), Input::Microphone),
        ] {
            assert!(
                matches!(parse_options(&bad, input), Err(Failure::Usage(_))),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn sizes_are_shown_in_mib() {
        assert_eq!(mib(1024 * 1024), "1.0 MiB");
        assert_eq!(mib(31_845_582 + 1_936_861), "32.2 MiB");
    }
}
