//! jisuno — local, offline dictation.
//!
//! Subcommands:
//!   * `app`        — start the dictation app (`app` feature)
//!   * `setup`      — download a model; `setup hyprland` sends the dictation
//!     key to Jisuno (Linux, see `hyprland_setup.rs`)
//!   * `models`     — list, download, verify or remove models
//!   * `transcribe` — capture from the mic (or `--wav`) and stream text
//!   * `serve`      — load a model once, then serve START/CANCEL/SHUTDOWN
//!     commands over stdin (see `serve.rs`)
//!   * `model`      — the running app's model: status, warm, unload
//!   * `ctl`        — send one command to the running app over its control
//!     socket (Hyprland binds call this on Linux; see `ipc.rs`)
//!
//! With no subcommand the app starts; a build without the app transcribes
//! from the mic. `transcribe` and `serve` write the line protocol in
//! [`protocol`] to **stdout**; logs go to stderr.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clap::{Args, Parser, Subcommand};
use jisuno_asr::setup::{self, Model};
use jisuno_asr::{tls, transcribe};
use jisuno_audio::{audio, mic};
use jisuno_logic::protocol;
use jisuno_logic::vad::{Vad, VadEvent};

use crate::ipc::{self, ClientError, Request, Response, Window};

#[derive(Parser)]
#[command(name = "jisuno", version, about = "Local, offline dictation")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Download a model. `setup hyprland` connects the dictation key instead.
    Setup(SetupArgs),
    /// List, download, verify, or remove models.
    Models(ModelsArgs),
    /// Transcribe from the microphone (default) or a WAV file.
    Transcribe(TranscribeArgs),
    /// Run as a persistent daemon: load models once, then serve
    /// START/CANCEL/SHUTDOWN commands over stdin.
    Serve(ServeArgs),
    /// The running app's model: status, warm, unload.
    Model(ModelArgs),
    /// Send one command to the running app (Hyprland binds call this).
    Ctl(CtlArgs),
    /// Run the ASR helper child (spawned by the app/worker; hidden).
    #[command(name = "asr-worker", hide = true)]
    AsrWorker,
    /// Start the dictation app.
    #[cfg(all(feature = "app", any(target_os = "macos", target_os = "linux")))]
    App(AppArgs),
}

#[derive(Args, Debug)]
#[command(args_conflicts_with_subcommands = true)]
struct SetupArgs {
    #[arg(long, default_value = "parakeet-tdt-0.6b-v3-int8")]
    model: String,
    /// Extra CA certificate (PEM) to trust, in addition to the OS store.
    /// Repeatable.
    #[arg(long = "ca-cert")]
    ca_cert: Vec<PathBuf>,
    /// Disable TLS certificate verification for downloads. Dangerous —
    /// only use on a trusted network as a last resort.
    #[arg(long)]
    insecure: bool,
    #[command(subcommand)]
    command: Option<SetupCommand>,
}

#[derive(Subcommand, Debug)]
enum SetupCommand {
    /// Send the dictation key to Jisuno. On Omarchy this makes Jisuno the
    /// dictation tool and adds its bar item. On plain Hyprland it writes the
    /// binds and prints the one line to add to your Hyprland config.
    #[cfg(target_os = "linux")]
    Hyprland {
        /// Give the key back and remove the files Jisuno wrote.
        #[arg(long)]
        undo: bool,
    },
}

#[derive(Args, Debug)]
struct CtlArgs {
    #[command(subcommand)]
    command: CtlCommand,
}

/// Each action is one line to the app's socket.
#[derive(Subcommand, Debug, Clone, PartialEq, Eq)]
enum CtlCommand {
    /// The dictation key went down: start listening.
    DictateStart,
    /// The dictation key went up: write the text.
    DictateStop,
    /// Stop without writing anything (Esc).
    Cancel,
    /// Open Settings.
    Settings,
    /// Open or close the panel.
    Menu,
    /// Open Setup.
    Setup,
    /// Load the model ahead of time.
    Warm,
    /// Unload the model.
    Unload,
    /// Press a fix button of the panel by its name, as `status` names it.
    Fix { name: String },
    /// Print the last dictations as JSON, newest first.
    Recent,
    /// Copy one of the last dictations: 0 is the newest.
    Copy { index: usize },
    /// Quit the app.
    Quit,
    /// Print the model state. `--waybar` prints one line of Waybar JSON and
    /// exits 0 even when the app is not running.
    Status {
        #[arg(long)]
        waybar: bool,
    },
}

#[derive(Args, Debug)]
struct ModelsArgs {
    /// Omit for the model list.
    #[command(subcommand)]
    command: Option<ModelsCommand>,
}

#[derive(Subcommand, Debug)]
enum ModelsCommand {
    /// Download a model (resumable, hash-verified, atomic install).
    Download {
        /// Registry id, e.g. parakeet-tdt-0.6b-v3-int8.
        model: String,
        /// Extra trusted CA certificate (PEM). Repeatable.
        #[arg(long = "ca-cert")]
        ca_cert: Vec<PathBuf>,
        /// Disable TLS certificate verification (last resort, insecure).
        #[arg(long)]
        insecure: bool,
    },
    /// Remove an installed model (refuses while it is downloading).
    Remove {
        /// Registry id, e.g. parakeet-tdt-0.6b-v3-int8.
        model: String,
    },
    /// Verify installed files against their pinned sha256 hashes.
    Verify {
        /// Registry id, e.g. parakeet-tdt-0.6b-v3-int8.
        model: String,
    },
    /// Install a model from a local export directory (see
    /// scripts/nemotron/export.py). Files are checked against the pinned
    /// hashes; text files may sit in the directory's parent.
    Import {
        /// Registry id, e.g. nemotron-speech-streaming-en-0.6b-int8.
        model: String,
        /// Export directory holding the graphs, e.g. the export's int8/.
        dir: PathBuf,
    },
}

#[derive(Args, Clone, Debug)]
#[cfg(all(feature = "app", any(target_os = "macos", target_os = "linux")))]
struct AppArgs {
    /// Substitute this WAV file for the microphone (hidden debug flag, `dev`
    /// builds only).
    #[cfg(feature = "dev")]
    #[arg(long, hide = true)]
    debug_wav: Option<PathBuf>,
    /// Simulate one internal dictate hold of this many ms (hidden debug
    /// flag, `dev` builds only; bypasses the event tap).
    #[cfg(feature = "dev")]
    #[arg(long, hide = true)]
    debug_hold_ms: Option<u64>,
    /// Open a window right after launch for screenshots (hidden debug
    /// flag, `dev` builds only): `popover`, `settings` or `setup`.
    #[cfg(feature = "dev")]
    #[arg(long, hide = true)]
    debug_open: Option<String>,
    /// Open Settings once after launch, so a desktop launcher shows a window.
    /// On Linux, a running instance is asked to open Settings instead, and
    /// this command exits 0.
    #[arg(long)]
    settings: bool,
}

#[derive(Args, Clone)]
struct ServeArgs {
    /// Model to use (parakeet-tdt-0.6b-v3-int8, parakeet-tdt-0.6b-v2-int8).
    #[arg(
        long,
        env = "JISUNO_MODEL",
        default_value = "parakeet-tdt-0.6b-v3-int8"
    )]
    model: String,
    /// Trailing-silence timeout, in milliseconds, before auto-stop.
    #[arg(long, env = "JISUNO_SILENCE_MS", default_value_t = 600)]
    silence_ms: u64,
    /// Minimum gap between live PARTIAL transcripts while listening, in
    /// milliseconds. Set to 0 to disable partials (emit only the final).
    #[arg(long, env = "JISUNO_PARTIAL_MS", default_value_t = 400)]
    partial_ms: u64,
}

#[derive(Args, Clone)]
struct TranscribeArgs {
    /// Model to use (parakeet-tdt-0.6b-v3-int8, parakeet-tdt-0.6b-v2-int8,
    /// nemotron-speech-streaming-en-0.6b-int8).
    #[arg(
        long,
        env = "JISUNO_MODEL",
        default_value = "parakeet-tdt-0.6b-v3-int8"
    )]
    model: String,
    /// Cache-aware chunk size in ms (Nemotron: 80, 160, 560, 1120). Omit for
    /// the model default; rejected by models without a latency setting.
    #[arg(long)]
    latency_ms: Option<u32>,
    /// Trailing-silence timeout, in milliseconds, before auto-stop.
    #[arg(long, env = "JISUNO_SILENCE_MS", default_value_t = 600)]
    silence_ms: u64,
    /// Transcribe this WAV file instead of capturing from the mic.
    #[arg(long)]
    wav: Option<PathBuf>,
}

impl TranscribeArgs {
    /// Defaults used when `transcribe` runs as the implicit command, honoring
    /// the same env vars clap would. Unused with the `app` feature, where bare
    /// `jisuno` starts the app instead.
    #[cfg_attr(
        all(feature = "app", any(target_os = "macos", target_os = "linux")),
        allow(dead_code)
    )]
    fn from_env() -> Self {
        let model =
            std::env::var("JISUNO_MODEL").unwrap_or_else(|_| "parakeet-tdt-0.6b-v3-int8".into());
        let silence_ms = std::env::var("JISUNO_SILENCE_MS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(600);
        Self {
            model,
            latency_ms: None,
            silence_ms,
            wav: None,
        }
    }
}

#[derive(Args, Debug)]
struct ModelArgs {
    /// status, warm, or unload.
    #[command(subcommand)]
    command: ModelCommand,
}

#[derive(Subcommand, Debug)]
enum ModelCommand {
    /// Print the model state (warm, loading, unloaded).
    Status,
    /// Start loading the model.
    Warm,
    /// Unload the model from memory.
    Unload,
}

/// Launch options for `jisuno app`. The hidden `--debug-*` flags exist only
/// in `dev` builds; their env twins are read by `AppOptions::from_env`.
#[cfg(all(feature = "app", any(target_os = "macos", target_os = "linux")))]
fn app_options(args: AppArgs) -> crate::app::AppOptions {
    let mut opts = crate::app::AppOptions::from_env();
    opts.open_settings = args.settings;
    #[cfg(feature = "dev")]
    {
        if args.debug_wav.is_some() {
            opts.debug_wav = args.debug_wav;
        }
        if args.debug_hold_ms.is_some() {
            opts.debug_hold_ms = args.debug_hold_ms;
        }
        if let Some(which) = args.debug_open.as_deref() {
            opts.debug_open = crate::app::DebugOpen::parse(which);
        }
    }
    opts
}

/// One socket round-trip. An error is printed (`error: Jisuno is not running`
/// when the app is down) and becomes exit code 1.
fn request(request: &Request) -> Result<Response, i32> {
    let error = match ipc::send(request) {
        Ok(response) if response.ok => return Ok(response),
        Ok(response) => response
            .error
            .unwrap_or_else(|| "request failed".to_string()),
        Err(ClientError::NotRunning) => "Jisuno is not running".to_string(),
        Err(ClientError::Failed(message)) => message,
    };
    eprintln!("error: {error}");
    Err(1)
}

/// `jisuno model …`: returns the exit code.
fn run_model(args: ModelArgs) -> i32 {
    let response = match request(&match args.command {
        ModelCommand::Status => Request::Status,
        ModelCommand::Warm => Request::Warm,
        ModelCommand::Unload => Request::Unload,
    }) {
        Ok(response) => response,
        Err(code) => return code,
    };
    match args.command {
        ModelCommand::Status => {
            println!("{}", response.state.as_deref().unwrap_or("unloaded"));
            // A second line only for a cache-aware model: scripts reading the
            // state line are unaffected.
            if let Some(ms) = response.latency_ms {
                println!("latency {ms} ms");
            }
        }
        ModelCommand::Warm | ModelCommand::Unload => println!("ok"),
    }
    0
}

/// The socket request for one `ctl` action.
fn ctl_request(command: &CtlCommand) -> Request {
    let open = |window| Request::Open { window };
    match command {
        CtlCommand::DictateStart => Request::Dictate { down: true },
        CtlCommand::DictateStop => Request::Dictate { down: false },
        CtlCommand::Cancel => Request::Cancel,
        CtlCommand::Settings => open(Window::Settings),
        CtlCommand::Menu => open(Window::Menu),
        CtlCommand::Setup => open(Window::Setup),
        CtlCommand::Warm => Request::Warm,
        CtlCommand::Unload => Request::Unload,
        CtlCommand::Fix { name } => Request::Fix { fix: name.clone() },
        CtlCommand::Recent => Request::Recent,
        CtlCommand::Copy { index } => Request::Copy { index: *index },
        CtlCommand::Quit => Request::Quit,
        CtlCommand::Status { .. } => Request::Status,
    }
}

/// Printed by `ctl status --waybar` when the app has not written its status file.
#[cfg(target_os = "linux")]
const WAYBAR_NOT_RUNNING: &str = r#"{"text":"","tooltip":"jisuno is not running","class":"off"}"#;

/// The `ctl status --waybar` line. On Linux it is the `status.json` the app
/// writes (`jisuno_platform::linux_status`); no file means the app is not
/// running. Other builds ask the app over the socket.
#[cfg(target_os = "linux")]
fn waybar_line() -> String {
    read_waybar_status().unwrap_or_else(|| WAYBAR_NOT_RUNNING.to_string())
}

#[cfg(target_os = "linux")]
fn read_waybar_status() -> Option<String> {
    let path = jisuno_platform::linux_status::status_path()?;
    let text = std::fs::read_to_string(path).ok()?;
    // Only print a document Waybar can parse.
    serde_json::from_str::<serde_json::Value>(&text).ok()?;
    Some(text.trim().to_string())
}

#[cfg(not(target_os = "linux"))]
fn waybar_line() -> String {
    ipc::waybar_json(&ipc::send(&Request::Status))
}

/// `jisuno ctl …`: returns the exit code. Actions print nothing on success;
/// `status` prints the state and `recent` prints JSON. `status --waybar`
/// always prints JSON, also when the app is down.
fn run_ctl(args: CtlArgs) -> i32 {
    if let CtlCommand::Status { waybar: true } = args.command {
        println!("{}", waybar_line());
        return 0;
    }
    let response = match request(&ctl_request(&args.command)) {
        Ok(response) => response,
        Err(code) => return code,
    };
    match args.command {
        CtlCommand::Status { .. } => {
            println!("{}", response.state.as_deref().unwrap_or("unloaded"));
        }
        CtlCommand::Recent => {
            let recent = response.recent.unwrap_or_default();
            println!("{}", serde_json::json!(recent));
        }
        _ => {}
    }
    0
}

/// `jisuno setup hyprland`: what the Connect button does, in words.
#[cfg(target_os = "linux")]
fn run_setup_hyprland(undo: bool) -> anyhow::Result<()> {
    use crate::hyprland_setup as setup;

    let omarchy = setup::on_omarchy();
    if undo {
        setup::undo()?;
        println!("The dictation key no longer goes to Jisuno.");
        if !omarchy {
            println!("Remove this line from your Hyprland config:");
            println!("  {}", setup::source_line()?);
        }
        return Ok(());
    }
    setup::connect()?;
    if omarchy {
        println!("Jisuno is Omarchy's dictation tool now. It wrote:");
        for file in setup::files() {
            println!("  {file}");
        }
        println!("Undo: jisuno setup hyprland --undo");
    } else {
        println!("The dictation key goes to Jisuno now.");
        println!("To keep it after a restart, add this line to your Hyprland config:");
        println!("  {}", setup::source_line()?);
    }
    Ok(())
}

fn run_models(args: ModelsArgs) -> anyhow::Result<()> {
    match args.command {
        None => setup::list(),
        Some(ModelsCommand::Download {
            model,
            ca_cert,
            insecure,
        }) => {
            let name = Model::parse(&model)?;
            let tls_opts = tls::TlsOptions {
                extra_ca_certs: ca_cert,
                insecure,
            };
            setup::download_with_progress(&name, &tls_opts, &AtomicBool::new(false))?;
            jisuno_logic::protocol::status("ready");
            Ok(())
        }
        Some(ModelsCommand::Remove { model }) => {
            let name = Model::parse(&model)?;
            setup::remove(&name)?;
            println!("{} removed", name.id());
            Ok(())
        }
        Some(ModelsCommand::Verify { model }) => {
            let name = Model::parse(&model)?;
            name.verify()?;
            println!("{} verified", name.id());
            Ok(())
        }
        Some(ModelsCommand::Import { model, dir }) => {
            let name = Model::parse(&model)?;
            setup::import(&name, &dir)?;
            println!("{} imported", name.id());
            Ok(())
        }
    }
}

/// Parse the command line and run the selected subcommand.
pub fn run() {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Setup(args)) => match args.command {
            #[cfg(target_os = "linux")]
            Some(SetupCommand::Hyprland { undo }) => run_setup_hyprland(undo),
            None => setup::run(
                &args.model,
                &tls::TlsOptions {
                    extra_ca_certs: args.ca_cert,
                    insecure: args.insecure,
                },
            ),
        },
        Some(Command::Models(args)) => run_models(args),
        Some(Command::Transcribe(args)) => run_transcribe(args),
        Some(Command::Serve(args)) => {
            crate::serve::run(&args.model, args.silence_ms, args.partial_ms)
        }
        Some(Command::Model(args)) => std::process::exit(run_model(args)),
        Some(Command::Ctl(args)) => std::process::exit(run_ctl(args)),
        // Always available and hidden: the app spawns this as its ASR
        // helper child, and `serve` could use it too.
        Some(Command::AsrWorker) => {
            if let Err(e) = jisuno_asr::worker::run_worker_stdio() {
                eprintln!("jisuno asr-worker: {e:#}");
                std::process::exit(1);
            }
            Ok(())
        }
        #[cfg(all(feature = "app", any(target_os = "macos", target_os = "linux")))]
        Some(Command::App(args)) => {
            crate::app::run(app_options(args));
            Ok(())
        }
        None => {
            #[cfg(all(feature = "app", any(target_os = "macos", target_os = "linux")))]
            {
                crate::app::run(crate::app::AppOptions::from_env());
                Ok(())
            }
            #[cfg(not(all(feature = "app", any(target_os = "macos", target_os = "linux"))))]
            {
                run_transcribe(TranscribeArgs::from_env())
            }
        }
    };

    if let Err(e) = result {
        protocol::error(&format!("{e:#}"));
        std::process::exit(1);
    }
}

fn run_transcribe(args: TranscribeArgs) -> anyhow::Result<()> {
    let model = Model::parse(&args.model)?;
    if !model.is_ready() {
        protocol::error(&format!(
            "no model found for '{}' — run: jisuno setup --model {}",
            model.id(),
            model.id()
        ));
        std::process::exit(1);
    }

    let opts = transcribe::LoadOptions {
        latency_ms: args.latency_ms,
        ..Default::default()
    };
    let mut transcriber = transcribe::load_session(model, &opts)?;
    let mut emit = |seg: &str| protocol::segment(seg);

    // File mode: handy for validating the inference path without a mic.
    if let Some(path) = &args.wav {
        protocol::status("transcribing");
        let pcm = audio::load_wav_16k_mono(path)?;
        transcriber.transcribe(&pcm, &mut emit)?;
        protocol::done();
        return Ok(());
    }

    // Mic mode: capture native-rate chunks, stop on trailing silence, then
    // resample the whole buffer to 16 kHz for transcription.
    let capture = mic::start()?;
    let input_rate = capture.input_rate;
    let mut vad = Vad::new(args.silence_ms);
    let mut raw: Vec<f32> = Vec::new();

    protocol::status("recording");
    // Loop ends on trailing-silence timeout, or when the sender drops (device
    // error / disconnect), which makes `recv` return `Err`.
    while let Ok(chunk) = capture.chunks.recv() {
        let event = vad.push(&chunk);
        raw.extend_from_slice(&chunk);
        if event == VadEvent::SilenceTimeout {
            break;
        }
    }
    capture.stop();

    if !vad.heard_speech() {
        protocol::status("transcribing");
        protocol::done();
        return Ok(());
    }

    protocol::status("transcribing");
    let pcm = audio::resample_to_16k(&raw, input_rate);
    transcriber.transcribe(&pcm, &mut emit)?;
    protocol::done();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("jisuno").chain(args.iter().copied()))
    }

    #[test]
    fn ctl_subcommands_parse_to_requests() {
        let cases: [(&[&str], Request); 7] = [
            (&["dictate-start"], Request::Dictate { down: true }),
            (&["dictate-stop"], Request::Dictate { down: false }),
            (&["cancel"], Request::Cancel),
            (
                &["menu"],
                Request::Open {
                    window: Window::Menu,
                },
            ),
            (
                &["fix", "connect-key"],
                Request::Fix {
                    fix: "connect-key".into(),
                },
            ),
            (&["copy", "2"], Request::Copy { index: 2 }),
            (&["quit"], Request::Quit),
        ];
        for (args, expected) in cases {
            match parse(&[&["ctl"], args].concat()).expect("parses").command {
                Some(Command::Ctl(ctl)) => {
                    assert_eq!(ctl_request(&ctl.command), expected, "{args:?}")
                }
                _ => panic!("not a ctl command: {args:?}"),
            }
        }
    }

    #[test]
    fn command_and_hands_free_actions_are_gone() {
        for action in [
            "command-start",
            "command-stop",
            "toggle",
            "pause",
            "confirm",
        ] {
            assert!(parse(&["ctl", action]).is_err(), "{action}");
        }
        assert!(parse(&["control", "list"]).is_err());
    }

    #[test]
    fn ctl_status_waybar_flag() {
        let cli = parse(&["ctl", "status", "--waybar"]).expect("parses");
        match cli.command {
            Some(Command::Ctl(ctl)) => {
                assert_eq!(ctl.command, CtlCommand::Status { waybar: true });
                assert_eq!(ctl_request(&ctl.command), Request::Status);
            }
            _ => panic!("not a ctl command"),
        }
        assert!(parse(&["ctl", "dictate-start", "--waybar"]).is_err());
    }

    #[test]
    fn setup_downloads_a_model_by_default() {
        match parse(&["setup"]).expect("parses").command {
            Some(Command::Setup(args)) => {
                assert_eq!(args.model, "parakeet-tdt-0.6b-v3-int8");
                assert!(args.command.is_none());
            }
            _ => panic!("not setup"),
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn setup_hyprland_connects_or_undoes() {
        for (args, expected) in [
            (&["setup", "hyprland"][..], false),
            (&["setup", "hyprland", "--undo"][..], true),
        ] {
            match parse(args).expect("parses").command {
                Some(Command::Setup(SetupArgs {
                    command: Some(SetupCommand::Hyprland { undo }),
                    ..
                })) => assert_eq!(undo, expected),
                _ => panic!("not setup hyprland"),
            }
        }
        assert!(parse(&["setup", "--model", "x", "hyprland"]).is_err());
    }
}
