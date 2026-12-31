//! The command line. Each stage of the app can be run and debugged alone through it; this is how
//! M0 is tested. The long-running daemon (`run`) arrives with M2.

use crate::asr::catalog::{self, DEFAULT_PACK, Pack};
use crate::asr::engine::{Engine, SAMPLE_RATE};
use crate::asr::fetch::HttpFetcher;
use crate::asr::install;
use crate::asr::source::{DiskSource, ModelSource};
use crate::audio::capture::{self, Capture};
use crate::config::{self, Config, Overrides};
use crate::error::{Error, Result};
use crate::{audio, paths};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

const HELP: &str = "\
vanuku-dictate: offline dictation, for Hindi, Marathi and Urdu out of the box, and 70+ more languages

USAGE:
    vanuku-dictate models [list]                 List language packs and whether they are installed
    vanuku-dictate models install [PACK]         Download, verify and install a pack (default: hi-mr-ur)
    vanuku-dictate models remove PACK            Delete an installed pack
    vanuku-dictate transcribe FILE [OPTIONS]     Print the text of a WAV recording
    vanuku-dictate bench FILE [OPTIONS]          Report load time, real-time factor and memory
    vanuku-dictate devices                       List microphones
    vanuku-dictate record [OPTIONS]              Record from the microphone until Enter, then transcribe

    vanuku-dictate setup [--pack PACK] [--yes] [--autostart|--no-autostart]
                                              One-time setup: settings, model, desktop entry, permissions
    vanuku-dictate run [--pack PACK] [--language CODE]
                                              Run the dictation daemon: hold the shortcut, speak, release
    vanuku-dictate start [--pack PACK] [--language CODE]
                                              Run the daemon in the background and give the terminal back
    vanuku-dictate stop                          End the running daemon
    vanuku-dictate autostart on|off              Start the daemon at login, or stop doing so
    vanuku-dictate insert-test [TEXT]            Paste a sample sentence after a countdown, to test insertion
    vanuku-dictate doctor [--pack PACK]          Check that everything dictation needs is in place

OPTIONS (record only):
    --device ID          Microphone to use, from `devices` (default: the system default)
    --save FILE          Also keep the recording as a 16 kHz mono WAV
    --max-seconds N      Stop automatically after N seconds (default: 120)

OPTIONS (transcribe, bench, record, and `run`, `start`, `setup`, `doctor` where shown above):
    --pack PACK          Language pack to use, from `models` (default: `pack` in the settings file,
                         else hi-mr-ur)
    --language CODE      Language inside the pack, as `models` shows it (default: `language` in the
                         settings file, else the first language of the pack)
    --incremental        Decode while the audio arrives and report what was ready at the end
    --live               Recognise as live mode would: report each finished sentence and partial text
    --realtime           With --live: deliver the audio at the speed it was spoken (default: as fast as possible)
    --low-cpu            With --live: tinyasr's setting for slower machines
    --chunk-ms MS        Chunk size for --incremental (default: 20)

    -h, --help           Show this help
    -V, --version        Show the version

Files are stored in $VANUKU_DICTATE_DATA, or the platform's data directory when that is unset.
";

pub fn run(args: Vec<String>) -> ExitCode {
    crate::logging::init();
    match dispatch(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Usage(message)) => {
            eprintln!("error: {message}\n\nRun `vanuku-dictate --help` for usage.");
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
        // Started by a double click on the app bundle: no arguments means "run".
        #[cfg(target_os = "macos")]
        None if crate::macos::in_app_bundle() => daemon_command(&["run".to_owned()]),
        None | Some("-h" | "--help" | "help") => {
            print!("{HELP}");
            Ok(())
        }
        Some("-V" | "--version") => {
            println!("vanuku-dictate {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("models" | "packs") => models(rest()),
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
            // The pack the settings name is marked, when the settings can be read.
            let in_use = config::config_path()
                .ok()
                .and_then(|path| Config::load(&path).ok())
                .map(|c| c.pack);
            let width = catalog::PACKS.iter().map(|p| p.id.len()).max().unwrap_or(0);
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
                    "{}{:<width$}  {:<13}  {:>9}  {}",
                    if in_use.as_deref() == Some(pack.id) {
                        "* "
                    } else {
                        "  "
                    },
                    pack.id,
                    state,
                    mib(pack.download_bytes()),
                    languages.join(", ")
                );
            }
            println!(
                "\n{} packs. `vanuku-dictate models install PACK` downloads one; `*` is the pack your settings use.",
                catalog::PACKS.len()
            );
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
    /// `--pack`, when given.
    pack: Option<String>,
    /// `--language`, when given.
    language: Option<String>,
    incremental: bool,
    /// `--live`: recognise the way the daemon's live mode would, and report each event.
    live: bool,
    /// `--live --realtime`: deliver audio at the speed it was spoken.
    realtime: bool,
    /// `--live --low-cpu`: tinyasr's option for slower machines.
    low_cpu: bool,
    chunk_ms: usize,
    device: Option<String>,
    save: Option<PathBuf>,
    max_seconds: u32,
}

fn parse_options(args: &[String], input: Input) -> std::result::Result<Options, Failure> {
    let mut options = Options {
        file: None,
        pack: None,
        language: None,
        incremental: false,
        live: false,
        realtime: false,
        low_cpu: false,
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
            "--pack" => options.pack = Some(value("--pack")?),
            "--language" => options.language = Some(value("--language")?),
            "--chunk-ms" => {
                options.chunk_ms = value("--chunk-ms")?
                    .parse::<usize>()
                    .ok()
                    .filter(|ms| *ms > 0)
                    .ok_or_else(|| usage("`--chunk-ms` must be a positive number"))?;
            }
            "--incremental" => options.incremental = true,
            "--live" => options.live = true,
            "--realtime" => options.realtime = true,
            "--low-cpu" => options.low_cpu = true,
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

/// The pack and language to use: the command line, else the settings file, else the defaults.
fn resolve(options: &Options) -> Result<(&'static Pack, &'static str)> {
    pick(Config::load(&config::config_path()?)?, options)
}

/// [`resolve`], given the settings.
fn pick(settings: Config, options: &Options) -> Result<(&'static Pack, &'static str)> {
    let config = settings.with_overrides(Overrides {
        pack: options.pack.as_deref(),
        language: options.language.as_deref(),
    })?;
    let pack = pack_named(&config.pack)?;
    let language = config.language_code(pack).ok_or_else(|| {
        Error::Config(format!(
            "language `{}` is not in pack `{}` (it has: {})",
            config.language,
            pack.id,
            pack.language_codes()
        ))
    })?;
    Ok((pack, language))
}

fn transcribe(args: &[String], bench: bool) -> std::result::Result<(), Failure> {
    let options = parse_options(args, Input::File)?;
    let (pack, language) = resolve(&options)?;
    let path = options.file.clone().unwrap_or_default();
    let samples = audio::read_wav(&path)?;
    decode(&options, pack, language, &samples, bench, None)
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
    let (pack, language) = resolve(&options)?;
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
    let engine = Engine::load(input, pack, language)?;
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
            "nothing was recorded; check the microphone is not muted (see `vanuku-dictate devices`)"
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
    decode(&options, pack, language, &samples, false, Some(engine))
}

/// Decode `samples` and print the text, with a report on stderr for `bench` and `--incremental`.
/// `engine` is reused when the caller has already loaded one.
fn decode(
    options: &Options,
    pack: &'static Pack,
    language: &str,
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
            language,
        )?,
    };
    let load = started.elapsed();

    if options.live {
        return decode_live(options, &engine, pack, samples);
    }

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

/// What the daemon commands share on the command line.
#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
struct DaemonArgs {
    pack: Option<String>,
    language: Option<String>,
    yes: bool,
    autostart: Option<bool>,
    seconds: u64,
    words: Vec<String>,
}

#[cfg(any(target_os = "linux", windows, target_os = "macos"))]
impl DaemonArgs {
    fn parse(rest: &[String]) -> std::result::Result<Self, Failure> {
        let mut parsed = DaemonArgs {
            pack: None,
            language: None,
            yes: false,
            autostart: None,
            seconds: 4,
            words: Vec::new(),
        };
        let mut i = 0;
        while i < rest.len() {
            let arg = rest[i].as_str();
            i += 1;
            // The value of an option is the argument after it.
            let mut value = |name: &str| -> std::result::Result<&String, Failure> {
                let v = rest
                    .get(i)
                    .ok_or_else(|| usage(format!("`{name}` needs a value")))?;
                i += 1;
                Ok(v)
            };
            match arg {
                "--pack" => parsed.pack = Some(value("--pack")?.clone()),
                "--language" => parsed.language = Some(value("--language")?.clone()),
                "--seconds" => {
                    parsed.seconds = value("--seconds")?
                        .parse()
                        .ok()
                        .filter(|s| (1..=60).contains(s))
                        .ok_or_else(|| usage("`--seconds` must be between 1 and 60"))?;
                }
                "--yes" | "-y" => parsed.yes = true,
                "--autostart" => parsed.autostart = Some(true),
                "--no-autostart" => parsed.autostart = Some(false),
                flag if flag.starts_with('-') => {
                    return Err(usage(format!("unknown option `{flag}`")));
                }
                word => parsed.words.push(word.to_owned()),
            }
        }
        Ok(parsed)
    }

    fn overrides(&self) -> Overrides<'_> {
        Overrides {
            pack: self.pack.as_deref(),
            language: self.language.as_deref(),
        }
    }

    /// `--pack` and `--language` as given, to hand on to the daemon `start` launches.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn forwarded(&self) -> Vec<String> {
        let mut out = Vec::new();
        for (flag, value) in [("--pack", &self.pack), ("--language", &self.language)] {
            if let Some(value) = value {
                out.extend([flag.to_owned(), value.clone()]);
            }
        }
        out
    }

    /// Commands that take no pack refuse one, so a mistake is never silently ignored.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    fn refuse_pack(&self, command: &str) -> std::result::Result<(), Failure> {
        match self.pack {
            Some(_) => Err(usage(format!("`{command}` does not take `--pack`"))),
            None => Ok(()),
        }
    }
}

#[cfg(target_os = "linux")]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    use crate::app;
    let a = DaemonArgs::parse(&args[1..])?;
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    match args[0].as_str() {
        "run" if words.is_empty() => app::run(a.overrides())?,
        "setup" if words.is_empty() => app::setup(a.yes, a.autostart, a.pack.as_deref())?,
        "doctor" if words.is_empty() => app::doctor(a.pack.as_deref())?,
        "start" if words.is_empty() => app::start(&a.forwarded())?,
        "stop" if words.is_empty() => {
            a.refuse_pack("stop")?;
            app::stop()?;
        }
        "autostart" if words == ["on"] || words == ["off"] => {
            a.refuse_pack("autostart")?;
            app::autostart(words == ["on"])?;
        }
        "insert-test" if words.len() <= 1 => {
            let config = app::load_config(a.overrides())?;
            app::insert_test(&config, words.first().copied(), a.seconds)?;
        }
        other => return Err(usage(format!("unexpected arguments for `{other}`"))),
    }
    Ok(())
}

#[cfg(windows)]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    use crate::windows::commands;
    let a = DaemonArgs::parse(&args[1..])?;
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    match args[0].as_str() {
        "run" if words.is_empty() => commands::run(a.overrides())?,
        "setup" if words.is_empty() => commands::setup(a.yes, a.autostart, a.pack.as_deref())?,
        "doctor" if words.is_empty() => commands::doctor(a.pack.as_deref())?,
        "insert-test" if words.len() <= 1 => {
            let config = commands::load_config(a.overrides())?;
            commands::insert_test(&config, words.first().copied(), a.seconds)?;
        }
        other => return Err(usage(format!("unexpected arguments for `{other}`"))),
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    use crate::macos::commands;
    let a = DaemonArgs::parse(&args[1..])?;
    let words: Vec<&str> = a.words.iter().map(String::as_str).collect();
    match args[0].as_str() {
        "run" if words.is_empty() => commands::run(a.overrides())?,
        "setup" if words.is_empty() => commands::setup(a.yes, a.autostart, a.pack.as_deref())?,
        "doctor" if words.is_empty() => commands::doctor(a.pack.as_deref())?,
        "start" if words.is_empty() => commands::start(&a.forwarded())?,
        "stop" if words.is_empty() => {
            a.refuse_pack("stop")?;
            commands::stop()?;
        }
        "autostart" if words == ["on"] || words == ["off"] => {
            a.refuse_pack("autostart")?;
            commands::set_autostart(words == ["on"])?;
        }
        "insert-test" if words.len() <= 1 => {
            let config = commands::load_config(a.overrides())?;
            commands::insert_test(&config, words.first().copied(), a.seconds)?;
        }
        other => return Err(usage(format!("unexpected arguments for `{other}`"))),
    }
    Ok(())
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
fn daemon_command(args: &[String]) -> std::result::Result<(), Failure> {
    Err(Failure::Error(Error::Other(format!(
        "`{}` is only available on Linux, Windows and macOS",
        args[0]
    ))))
}

/// `--live`: push the recording to a live recognition in chunks, as fast as it will go, and report
/// every event with the audio time it came out at, how long the push took, and how stale the text
/// was. Then compare the result with decoding the whole recording at once.
fn decode_live(
    options: &Options,
    engine: &Engine,
    pack: &'static Pack,
    samples: &[f32],
) -> std::result::Result<(), Failure> {
    use crate::asr::engine::{LiveEvent, Recognizer};
    let seconds = samples.len() as f64 / f64::from(SAMPLE_RATE);
    // Live mode feeds about 100 ms at a time, so that is the default here.
    let chunk = SAMPLE_RATE as usize
        * if options.chunk_ms == 20 {
            100
        } else {
            options.chunk_ms
        }
        / 1000;
    let report = |line: String| eprintln!("{line}");
    report(format!(
        "language        {} ({}), {seconds:.2} s of audio, {} ms chunks",
        engine.language(),
        pack.id,
        chunk * 1000 / SAMPLE_RATE as usize
    ));

    let mut live = engine.live_with(tinyasr::Options {
        low_cpu: options.low_cpu,
        ..Default::default()
    })?;
    let mut live_text = String::new();
    let mut last_partial = String::new();
    let (mut commits, mut partials) = (0usize, 0usize);
    let (mut slowest, mut total) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
    let mut pushed = 0usize;
    let mut show = |at: f64, took: std::time::Duration, events: Vec<LiveEvent>| {
        for event in events {
            match event {
                LiveEvent::Commit(text) => {
                    commits += 1;
                    eprintln!(
                        "  {at:>6.2} s  push {:>4} ms  COMMIT   {text}",
                        took.as_millis()
                    );
                    live_text.push_str(&text);
                    last_partial.clear();
                }
                LiveEvent::Partial(text) => {
                    if text != last_partial {
                        partials += 1;
                        eprintln!(
                            "  {at:>6.2} s  push {:>4} ms  partial  {text}",
                            took.as_millis()
                        );
                        last_partial = text;
                    }
                }
            }
        }
    };

    let wall = Instant::now();
    for block in samples.chunks(chunk.max(1)) {
        pushed += block.len();
        if options.realtime {
            // The audio of this block has only been spoken once its last sample is in.
            let due = std::time::Duration::from_secs_f64(pushed as f64 / f64::from(SAMPLE_RATE));
            if let Some(wait) = due.checked_sub(wall.elapsed()) {
                std::thread::sleep(wait);
            }
        }
        let started = Instant::now();
        let events = live.push(block)?;
        let took = started.elapsed();
        slowest = slowest.max(took);
        total += took;
        show(pushed as f64 / f64::from(SAMPLE_RATE), took, events);
    }
    let started = Instant::now();
    let events = live.finish();
    let finish = started.elapsed();
    show(seconds, finish, events);
    drop(show);

    report(format!(
        "pushing         {:.2} s in total over the audio; slowest push {} ms; finish took {} ms",
        total.as_secs_f64(),
        slowest.as_millis(),
        finish.as_millis()
    ));
    report(format!(
        "events          {commits} commit(s), {partials} distinct partial(s); {:.2} s wall for {seconds:.2} s of audio",
        wall.elapsed().as_secs_f64()
    ));
    if let Some(peak) = peak_memory_bytes() {
        report(format!("peak memory     {}", mib(peak)));
    }

    let whole = engine.transcribe(samples)?;
    let live_text = live_text.trim().to_owned();
    println!("{live_text}");
    if live_text == whole {
        report("on-release      identical to decoding the whole recording at once".into());
    } else {
        report(format!(
            "on-release      DIFFERENT:\n  live        {live_text}\n  on-release  {whole}"
        ));
    }
    Ok(())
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
            (o.pack.as_deref(), o.language.as_deref(), o.incremental),
            (None, None, false)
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
            (o.language.as_deref(), o.incremental, o.chunk_ms),
            (Some("mr"), true, 40)
        );
        assert_eq!(o.file, Some(PathBuf::from("a.wav")));
    }

    #[test]
    fn a_pack_can_be_named_for_every_audio_command() {
        let o = parse_options(
            &args(&["--pack", "en-es-it-pt", "--language", "es", "a.wav"]),
            Input::File,
        )
        .ok()
        .unwrap();
        assert_eq!(
            (o.pack.as_deref(), o.language.as_deref()),
            (Some("en-es-it-pt"), Some("es"))
        );
        let o = parse_options(&args(&["--pack", "en-fa"]), Input::Microphone)
            .ok()
            .unwrap();
        assert_eq!(o.pack.as_deref(), Some("en-fa"));
        assert!(matches!(
            parse_options(&args(&["a.wav", "--pack"]), Input::File),
            Err(Failure::Usage(_))
        ));
    }

    #[test]
    fn the_pack_to_use_comes_from_the_command_line_first() {
        let resolve = |o: &Options| pick(Config::default(), o);
        let o = parse_options(&args(&["a.wav"]), Input::File).ok().unwrap();
        let (pack, language) = resolve(&o).unwrap();
        assert_eq!((pack.id, language), (DEFAULT_PACK, "hi"));

        let o = parse_options(&args(&["--pack", "en-ru-uk", "a.wav"]), Input::File)
            .ok()
            .unwrap();
        let (pack, language) = resolve(&o).unwrap();
        assert_eq!((pack.id, language), ("en-ru-uk", "en"));

        let o = parse_options(
            &args(&["--pack", "en-ru-uk", "--language", "Russian", "a.wav"]),
            Input::File,
        )
        .ok()
        .unwrap();
        assert_eq!(resolve(&o).unwrap().1, "ru");

        let o = parse_options(
            &args(&["--pack", "en-km", "--language", "hi", "a.wav"]),
            Input::File,
        )
        .ok()
        .unwrap();
        let err = resolve(&o).unwrap_err().to_string();
        assert!(err.contains("en, km"), "{err}");

        let o = parse_options(&args(&["--pack", "nope", "a.wav"]), Input::File)
            .ok()
            .unwrap();
        assert!(resolve(&o).unwrap_err().to_string().contains("nope"));

        // The settings come next: a pack there is used when the command line says nothing.
        let settings = Config::parse("pack = \"en-fa\"\nlanguage = \"fa\"").unwrap();
        let o = parse_options(&args(&["a.wav"]), Input::File).ok().unwrap();
        let (pack, language) = pick(settings, &o).unwrap();
        assert_eq!((pack.id, language), ("en-fa", "fa"));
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
