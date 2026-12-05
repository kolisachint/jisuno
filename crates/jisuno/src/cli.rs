//! jisuno — local, offline voice-to-text for the terminal.
//!
//! Subcommands:
//!   * `setup`      — download a model (first-run wizard)
//!   * `models`     — list installed models
//!   * `transcribe` — capture from the mic (or `--wav`) and stream text
//!   * `serve`      — load models once, then serve START/CANCEL/SHUTDOWN
//!     commands over stdin (see `serve.rs`)
//!   * `control`    — list/add/remove/validate voice-control commands for agents
//!     (see `control.rs`)
//!   * `ctl`        — send one command to the running app over its control
//!     socket (Hyprland binds call this on Linux; see `ipc.rs`)
//!   * `setup hyprland` — write `~/.config/hypr/jisuno.conf` from keybindings.json
//!
//! With no subcommand, `transcribe` runs. All output the consumer cares about
//! goes to **stdout** as the line protocol in [`protocol`]; logs go to stderr.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

use clap::{Args, Parser, Subcommand};
use jisuno_asr::setup::{self, Model};
use jisuno_asr::{tls, transcribe};
use jisuno_audio::{audio, mic};
use jisuno_logic::hyprland::BindTarget;
use jisuno_logic::protocol;
use jisuno_logic::vad::{Vad, VadEvent};

use crate::control;

#[derive(Parser)]
#[command(name = "jisuno", version, about = "Local offline voice-to-text")]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// First-run setup: download a model. `setup hyprland` writes the
    /// Hyprland bindings instead.
    Setup(SetupArgs),
    /// List, download, verify, or remove models.
    Models(ModelsArgs),
    /// Transcribe from the microphone (default) or a WAV file.
    Transcribe(TranscribeArgs),
    /// Run as a persistent daemon: load models once, then serve
    /// START/CANCEL/SHUTDOWN commands over stdin.
    Serve(ServeArgs),
    /// Agent CLI for voice-control-config.json: list, add, remove, validate.
    Control {
        #[command(subcommand)]
        command: control::ControlCommand,
    },
    /// Talk to the running menu bar app over its control socket.
    Model(ModelArgs),
    /// Send one command to the running app (Hyprland binds call this).
    Ctl(CtlArgs),
    /// Run the ASR helper child (spawned by the app/worker; hidden).
    #[command(name = "asr-worker", hide = true)]
    AsrWorker,
    /// Start the menu bar app (macOS, `app` feature).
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
    /// Write the Hyprland binds from keybindings.json. Stock Hyprland: writes
    /// ~/.config/hypr/jisuno.conf and prints the `source` line to add to
    /// hyprland.conf. Omarchy (lua layout): writes ~/.config/jisuno/shortcuts.lua,
    /// which Omarchy loads when jisuno is the default dictation backend.
    /// Never edits the compositor config.
    Hyprland,
}

#[derive(Args, Debug)]
struct CtlArgs {
    #[command(subcommand)]
    command: CtlCommand,
}

/// Each action is one line to the app's socket. Press/release pairs are
/// `dictate-start`/`dictate-stop` (Right ⌥ hold) and `command-start`/`command-stop`
/// (Right ⌘ hold).
#[derive(Subcommand, Debug, Clone, Copy, PartialEq, Eq)]
enum CtlCommand {
    /// Right ⌥ down: start dictation.
    DictateStart,
    /// Right ⌥ up: stop and transcribe.
    DictateStop,
    /// Right ⌘ down: start a command phrase.
    CommandStart,
    /// Right ⌘ up: stop and run the phrase.
    CommandStop,
    /// Hands-free toggle (⌃⌥Space).
    Toggle,
    /// Pause or resume a hands-free session.
    Pause,
    /// Cancel the current utterance or pending confirm (Esc).
    Cancel,
    /// Run the pending confirmed command (Return).
    Confirm,
    /// Open Settings.
    Settings,
    /// Open the menu bar popover.
    Menu,
    /// Load the model ahead of time.
    Warm,
    /// Unload the model.
    Unload,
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
    /// flag, `dev` builds only): `popover`, `settings` or `welcome`.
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
    /// the same env vars clap would. Unused with the `app` feature on macOS,
    /// where bare `jisuno` starts the menu bar app instead.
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

/// Parse the command line and run the selected subcommand.
/// `jisuno models` and its `download`/`remove`/`verify` subcommands.
/// Exit codes: 0 ok, 1 error (mapped by [`run`]).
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

/// `jisuno model ...`: one socket round-trip. Exit 1 with
/// `error: Jisuno is not running` when the app is down.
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

fn run_model(args: ModelArgs) -> i32 {
    use crate::ipc::{self, ClientError, Request};

    let request = match args.command {
        ModelCommand::Status => Request::Status,
        ModelCommand::Warm => Request::Warm,
        ModelCommand::Unload => Request::Unload,
    };
    let response = match ipc::send(&request) {
        Err(ClientError::NotRunning) => {
            eprintln!("error: Jisuno is not running");
            return 1;
        }
        Err(ClientError::Failed(message)) => {
            eprintln!("error: {message}");
            return 1;
        }
        Ok(response) => response,
    };
    if !response.ok {
        eprintln!(
            "error: {}",
            response.error.as_deref().unwrap_or("request failed")
        );
        return 1;
    }
    match args.command {
        ModelCommand::Status => {
            println!("{}", response.state.as_deref().unwrap_or("unloaded"));
            // A second line only for a cache-aware model: scripts reading the
            // state line are unaffected.
            if let Some(ms) = response.latency_ms {
                println!("latency {ms} ms");
            }
        }
        ModelCommand::Warm | ModelCommand::Unload => {
            println!("ok");
        }
    }
    0
}

/// The socket request for one `ctl` action.
fn ctl_request(command: CtlCommand) -> crate::ipc::Request {
    use crate::ipc::{HoldKey, Request, Window};
    match command {
        CtlCommand::DictateStart => Request::Key {
            key: HoldKey::Dictate,
            down: true,
        },
        CtlCommand::DictateStop => Request::Key {
            key: HoldKey::Dictate,
            down: false,
        },
        CtlCommand::CommandStart => Request::Key {
            key: HoldKey::Command,
            down: true,
        },
        CtlCommand::CommandStop => Request::Key {
            key: HoldKey::Command,
            down: false,
        },
        CtlCommand::Toggle => Request::Toggle,
        CtlCommand::Pause => Request::Pause,
        CtlCommand::Cancel => Request::Cancel,
        CtlCommand::Confirm => Request::Confirm,
        CtlCommand::Settings => Request::Open {
            window: Window::Settings,
        },
        CtlCommand::Menu => Request::Open {
            window: Window::Menu,
        },
        CtlCommand::Warm => Request::Warm,
        CtlCommand::Unload => Request::Unload,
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
fn waybar_line(_command: CtlCommand) -> String {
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
fn waybar_line(command: CtlCommand) -> String {
    crate::ipc::waybar_json(&crate::ipc::send(&ctl_request(command)))
}

/// `jisuno ctl ...`: one socket round-trip. Actions print nothing on success;
/// `status` prints the state. Exit 1 with `error: Jisuno is not running` when
/// the app is down, except `status --waybar`, which always prints JSON.
fn run_ctl(args: CtlArgs) -> i32 {
    use crate::ipc::{self, ClientError};

    if let CtlCommand::Status { waybar: true } = args.command {
        println!("{}", waybar_line(args.command));
        return 0;
    }
    let response = match ipc::send(&ctl_request(args.command)) {
        Err(ClientError::NotRunning) => {
            eprintln!("error: Jisuno is not running");
            return 1;
        }
        Err(ClientError::Failed(message)) => {
            eprintln!("error: {message}");
            return 1;
        }
        Ok(response) => response,
    };
    if !response.ok {
        eprintln!(
            "error: {}",
            response.error.as_deref().unwrap_or("request failed")
        );
        return 1;
    }
    if let CtlCommand::Status { .. } = args.command {
        println!("{}", response.state.as_deref().unwrap_or("unloaded"));
    }
    0
}

/// `jisuno setup hyprland`: generate the binds from the user's
/// keybindings.json (defaults when the file does not exist yet). Stock
/// Hyprland gets `~/.config/hypr/jisuno.conf`; Omarchy's lua layout gets
/// `~/.config/jisuno/shortcuts.lua` (see [`BindTarget`]).
fn run_setup_hyprland() -> anyhow::Result<()> {
    use jisuno_logic::hyprland;

    let (path, target) = write_hyprland_config()?;
    println!("wrote {}", path.display());
    match target {
        BindTarget::Conf => {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let shown = hyprland::tilde_path(&path, home.as_deref());
            println!("add this line to hyprland.conf (it is not edited for you):");
            println!("  {}", hyprland::source_line(&shown));
        }
        BindTarget::ShortcutsLua => {
            println!("Omarchy loads this file when jisuno is the default dictation backend.");
            match default_dictation_backend().as_deref() {
                Some("jisuno") => {
                    println!("it is: reload Hyprland (`hyprctl reload`) to pick up the binds.")
                }
                Some(other) => println!(
                    "`{other}` is selected now; the binds load once jisuno is selected, then reload Hyprland."
                ),
                None => println!(
                    "reload Hyprland (`hyprctl reload`) once `omarchy-default-dictation` prints `jisuno`."
                ),
            }
        }
    }
    Ok(())
}

/// Best-effort read of Omarchy's selected dictation backend (`None` when the
/// helper is missing or fails; never an error).
fn default_dictation_backend() -> Option<String> {
    let output = std::process::Command::new("omarchy-default-dictation")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let backend = String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()?
        .trim()
        .to_string();
    if backend.is_empty() {
        None
    } else {
        Some(backend)
    }
}

/// The Hyprland config dir: `$XDG_CONFIG_HOME/hypr`, else `$HOME/.config/hypr`.
fn hypr_config_dir() -> Option<PathBuf> {
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match xdg.filter(|p| !p.as_os_str().is_empty()) {
        Some(xdg) => Some(xdg.join("hypr")),
        None => home
            .filter(|p| !p.as_os_str().is_empty())
            .map(|home| home.join(".config").join("hypr")),
    }
}

/// Which bindings file `setup hyprland` writes here (see [`BindTarget`]).
/// The sourced `.conf` wins; otherwise Omarchy's lua layout takes the
/// backend `shortcuts.lua` Omarchy loads itself.
pub(crate) fn hyprland_bind_target() -> BindTarget {
    use jisuno_logic::hyprland;

    // Sourced means hyprland.conf exists and wires the generated file in; a
    // stray unsourced .conf must not pin the .conf output (it never loads).
    let conf_sourced = hypr_config_dir()
        .map(|dir| dir.join("hyprland.conf"))
        .filter(|path| path.exists())
        .and_then(|path| std::fs::read_to_string(path).ok())
        .is_some_and(|text| hyprland::conf_sources_jisuno(&text));
    let lua_exists = hypr_config_dir().is_some_and(|dir| dir.join("hyprland.lua").exists());
    // An empty OMARCHY_PATH counts as unset, like the empty-filtering path
    // helpers above.
    let omarchy_env = std::env::var_os("OMARCHY_PATH").is_some_and(|v| !v.is_empty());
    hyprland::select_target(conf_sourced, lua_exists, omarchy_env)
}

/// Where the Hyprland bindings file lives: `$XDG_CONFIG_HOME/hypr/jisuno.conf`,
/// else `$HOME/.config/hypr/jisuno.conf`.
pub(crate) fn hyprland_conf_path() -> anyhow::Result<PathBuf> {
    use anyhow::Context;
    use jisuno_logic::hyprland;

    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    hyprland::conf_path(xdg.as_deref(), home.as_deref())
        .context("neither HOME nor XDG_CONFIG_HOME is set")
}

/// Write the Hyprland bindings file from keybindings.json (defaults when the
/// file does not exist yet). Shared by `setup hyprland` and the Linux app's
/// Write Hyprland config button. Returns the path written and which file it
/// is ([`BindTarget`]). Never edits the compositor config.
pub(crate) fn write_hyprland_config() -> anyhow::Result<(PathBuf, BindTarget)> {
    use anyhow::{anyhow, Context};
    use jisuno_logic::hyprland;
    use jisuno_logic::keybindings;
    use jisuno_logic::settings::{write_atomic, ConfigDir};

    let dir = ConfigDir::resolve()?;
    let bindings = match std::fs::read_to_string(dir.keybindings_path()) {
        Ok(text) => keybindings::parse(&text).map_err(|errors| {
            let lines: Vec<String> = errors
                .iter()
                .map(|d| format!("line {}: {}", d.line, d.message))
                .collect();
            anyhow!("keybindings.json is invalid: {}", lines.join("; "))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => keybindings::defaults(),
        Err(e) => return Err(e).context("reading keybindings.json"),
    };

    // The binds run this binary by absolute path (Hyprland's exec has no
    // PATH guarantee for the session), so write the path that generated them.
    let exe = std::env::current_exe().context("finding the jisuno binary")?;
    let target = hyprland_bind_target();
    let path = match target {
        BindTarget::Conf => {
            let path = hyprland_conf_path()?;
            write_atomic(&path, &hyprland::generate(&bindings, &exe)?)?;
            path
        }
        BindTarget::ShortcutsLua => {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
            let path = hyprland::shortcuts_lua_path(xdg.as_deref(), home.as_deref())
                .context("neither HOME nor XDG_CONFIG_HOME is set")?;
            // `write_atomic` creates parents (see `settings::write_atomic`).
            write_atomic(&path, &hyprland::generate_shortcuts_lua(&bindings, &exe)?)?;
            path
        }
    };
    // Switching targets leaves the other file behind. Never delete it (it may
    // hold the user's own binds): warn when it can still load, note otherwise.
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let xdg = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from);
    if let (Some(conf), Some(lua)) = (
        hyprland_conf_path().ok(),
        hyprland::shortcuts_lua_path(xdg.as_deref(), home.as_deref()),
    ) {
        let other = target.other_path(&conf, &lua);
        if other != path.as_path() && other.exists() {
            match target {
                // A sourced `.conf` would have won, so this one is unused.
                BindTarget::ShortcutsLua => {
                    eprintln!(
                        "note: {} is no longer used (nothing sources it).",
                        other.display()
                    );
                    eprintln!("  remove it when convenient (it is never deleted for you).");
                }
                BindTarget::Conf => {
                    eprintln!(
                        "warning: {} still exists and Hyprland loads it too.",
                        other.display()
                    );
                    eprintln!("  remove it to avoid double binds (it is never deleted for you).");
                }
            }
        }
    }
    Ok((path, target))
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

pub fn run() {
    let cli = Cli::parse();
    let result = match cli.command {
        Some(Command::Setup(args)) => match args.command {
            Some(SetupCommand::Hyprland) => run_setup_hyprland(),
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
        Some(Command::Control { command }) => std::process::exit(control::run(command)),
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
            // With the `app` feature on macOS, bare `jisuno` starts the menu
            // bar app; everywhere else it transcribes from the mic.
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
    use crate::ipc::{HoldKey, Request, Window};

    fn parse(args: &[&str]) -> Result<Cli, clap::Error> {
        Cli::try_parse_from(std::iter::once("jisuno").chain(args.iter().copied()))
    }

    #[test]
    fn ctl_subcommands_parse_to_requests() {
        let cases: [(&[&str], Request); 6] = [
            (
                &["ctl", "dictate-start"],
                Request::Key {
                    key: HoldKey::Dictate,
                    down: true,
                },
            ),
            (
                &["ctl", "command-stop"],
                Request::Key {
                    key: HoldKey::Command,
                    down: false,
                },
            ),
            (&["ctl", "toggle"], Request::Toggle),
            (&["ctl", "pause"], Request::Pause),
            (&["ctl", "cancel"], Request::Cancel),
            (
                &["ctl", "menu"],
                Request::Open {
                    window: Window::Menu,
                },
            ),
        ];
        for (args, expected) in cases {
            let cli = parse(args).expect("parses");
            match cli.command {
                Some(Command::Ctl(ctl)) => {
                    assert_eq!(ctl_request(ctl.command), expected, "{args:?}")
                }
                _ => panic!("not a ctl command: {args:?}"),
            }
        }
    }

    #[test]
    fn ctl_status_waybar_flag() {
        let cli = parse(&["ctl", "status", "--waybar"]).expect("parses");
        match cli.command {
            Some(Command::Ctl(ctl)) => {
                assert_eq!(ctl.command, CtlCommand::Status { waybar: true });
                assert_eq!(ctl_request(ctl.command), Request::Status);
            }
            _ => panic!("not a ctl command"),
        }
        assert!(parse(&["ctl", "dictate-start", "--waybar"]).is_err());
    }

    #[test]
    fn setup_keeps_model_flags_and_adds_hyprland() {
        match parse(&["setup"]).expect("parses").command {
            Some(Command::Setup(args)) => {
                assert_eq!(args.model, "parakeet-tdt-0.6b-v3-int8");
                assert!(args.command.is_none());
            }
            _ => panic!("not setup"),
        }
        match parse(&["setup", "hyprland"]).expect("parses").command {
            Some(Command::Setup(args)) => {
                assert!(matches!(args.command, Some(SetupCommand::Hyprland)));
            }
            _ => panic!("not setup"),
        }
        assert!(parse(&["setup", "--model", "x", "hyprland"]).is_err());
    }
}
