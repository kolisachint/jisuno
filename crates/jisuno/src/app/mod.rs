//! The Jisuno app: hold the dictation key, speak, let go, and the text goes in
//! at the cursor.
//!
//! GPUI is the app runtime: it owns the run loop and the windows. One driver
//! owns everything else: a 20 ms timer ([`AppState::tick`]) drains the key tap
//! or the control socket, the microphone, the model worker and the windows,
//! feeds the pure hold machine (`jisuno_logic::hold`) and carries out its
//! effects. Nothing slow runs on it: models live in a helper process behind a
//! worker thread, and system checks that start programs run on their own.
//!
//! This file starts the app. `state` owns the data; the other modules each own
//! one group of `impl AppState` methods.

mod access;
mod bench;
mod config;
mod hud;
mod keys;
mod log;
mod model;
mod panel;
mod pipeline;
mod screen;
mod settings_window;
mod setup_window;
mod socket;
mod state;
mod status;
mod worker;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{atomic::AtomicBool, mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use gpui::{ActivationPolicy, App, AsyncApp, QuitMode};
use jisuno_logic::embedded;
use jisuno_logic::hold::HoldMachine;
use jisuno_logic::keybindings;
use jisuno_logic::settings::{self, ConfigDir, Settings};
use jisuno_platform::status_item::{MenuAction, StatusItem};
use jisuno_ui::hud_model::{HudState, Problem};
use jisuno_ui::tokens::ThemeJson;

use self::access::Access;
use self::bench::Bench;
use self::config::LoadError;
use self::log::stamp;
use self::model::{model_ref, ModelState};
use self::socket::{HookRequest, SocketSnapshot};
use self::state::{AppState, DebugHold, LEVEL_HISTORY, TICK_MS};
use crate::ipc::{self, Request, Window};

/// Launch options for the app.
#[derive(Debug, Clone, Default)]
pub struct AppOptions {
    /// Substitute this WAV file for the microphone (hidden debug flag).
    pub debug_wav: Option<PathBuf>,
    /// Simulate one hold of the dictation key of this many ms, starting ~1 s
    /// after launch (hidden debug flag).
    pub debug_hold_ms: Option<u64>,
    /// Open a window right after launch for screenshots (hidden debug
    /// flag, `JISUNO_DEBUG_OPEN` or `--debug-open`).
    pub debug_open: Option<DebugOpen>,
    /// Open Settings once after launch (`jisuno app --settings`). A first run
    /// shows Setup instead.
    pub open_settings: bool,
}

/// Which window to open after launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "dev"), allow(dead_code))]
pub enum DebugOpen {
    Popover,
    Settings,
    Setup,
}

#[cfg(feature = "dev")]
impl DebugOpen {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "popover" => Some(Self::Popover),
            "settings" => Some(Self::Settings),
            "setup" => Some(Self::Setup),
            _ => None,
        }
    }
}

impl AppOptions {
    /// Launch options from the environment. The `JISUNO_DEBUG_*` hooks are
    /// read only in `dev` builds; release always gets the defaults.
    pub fn from_env() -> Self {
        #[cfg(feature = "dev")]
        {
            Self {
                debug_wav: std::env::var("JISUNO_DEBUG_WAV").ok().map(PathBuf::from),
                debug_hold_ms: std::env::var("JISUNO_DEBUG_HOLD_MS")
                    .ok()
                    .and_then(|s| s.parse().ok()),
                debug_open: std::env::var("JISUNO_DEBUG_OPEN")
                    .ok()
                    .and_then(|s| DebugOpen::parse(&s)),
                open_settings: false,
            }
        }
        #[cfg(not(feature = "dev"))]
        {
            Self::default()
        }
    }
}

/// The settings files as they are at launch.
struct Files {
    dir: ConfigDir,
    /// There was no settings.json: Jisuno runs for the first time.
    first_run: bool,
    settings: Settings,
    bindings: keybindings::Keybindings,
    theme: ThemeJson,
    /// What is wrong with a file, by its name. Its defaults are used.
    errors: BTreeMap<&'static str, String>,
}

impl Files {
    fn load(start: Instant) -> anyhow::Result<Self> {
        let dir = ConfigDir::resolve()?;
        let first_run = !dir.settings_path().exists();
        for path in dir.ensure_first_run(&embedded::first_run_files())? {
            stamp(start, &format!("wrote {}", path.display()));
        }
        let mut errors = BTreeMap::new();
        fn or_default<T>(
            loaded: Result<T, LoadError>,
            file: &'static str,
            errors: &mut BTreeMap<&'static str, String>,
            default: impl FnOnce() -> T,
        ) -> T {
            loaded.unwrap_or_else(|e| {
                let (LoadError::Unreadable(message) | LoadError::Mistake(message)) = e;
                errors.insert(file, message);
                default()
            })
        }
        let settings = or_default(
            config::load_settings(&dir),
            config::SETTINGS,
            &mut errors,
            Settings::default,
        );
        let bindings = or_default(
            config::load_bindings(&dir),
            config::KEYBINDINGS,
            &mut errors,
            keybindings::defaults,
        );
        let theme = or_default(
            config::load_theme(&dir),
            config::THEME,
            &mut errors,
            ThemeJson::default,
        );
        for message in errors.values() {
            stamp(start, &format!("config error: {message}"));
        }
        Ok(Self {
            dir,
            first_run,
            settings,
            bindings,
            theme,
            errors,
        })
    }
}

/// Start the app and run it until Quit.
pub fn run(opts: AppOptions) {
    let start = Instant::now();
    if cfg!(target_os = "linux") {
        hand_off_to_running_instance();
    }
    log::redirect_stderr_to_log();
    let files = Files::load(start).unwrap_or_else(|e| fail(&format!("{e:#}")));

    let (hook_tx, hook_rx) = mpsc::channel();
    // Settings is the window a launcher waits for. A first run shows Setup.
    if opts.open_settings && !files.first_run {
        let _ = hook_tx.send(HookRequest::Open(Window::Settings));
    }
    let snapshot = Arc::new(Mutex::new(SocketSnapshot::default()));
    let socket_path = match socket::start(snapshot.clone(), hook_tx) {
        Ok(path) => Some(path),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if cfg!(target_os = "linux") {
                hand_off_to_running_instance();
            }
            fail(&e.to_string())
        }
        Err(e) => {
            stamp(start, &format!("control socket: {e:#} (going on without)"));
            None
        }
    };
    config::refresh_system_binds();

    gpui_platform::application().run(move |cx: &mut App| {
        cx.set_activation_policy(ActivationPolicy::Accessory);
        // The app lives on its bar item, not on windows: GPUI's Linux default
        // would end it when the first overlay closes.
        cx.set_quit_mode(QuitMode::Explicit);
        if let Err(e) = jisuno_ui::hud_view::load_system_fonts(cx) {
            stamp(start, &format!("system fonts: {e:#}"));
        }
        let (menu_tx, menu_rx) = mpsc::channel();
        let status = StatusItem::new(menu_tx)
            .unwrap_or_else(|e| fail(&format!("the bar item did not start: {e:#}")));
        let at_login = files.settings.model_load == settings::ModelLoad::AtLogin;
        let mut state = AppState::new(start, opts, files, status, menu_rx, hook_rx, snapshot);
        if at_login {
            state.start_load(cx, "at login");
        }
        state.apply_login_item(cx);
        let state = Rc::new(RefCell::new(state));
        cx.spawn(async move |cx: &mut AsyncApp| {
            while !cx.update(|cx| state.borrow_mut().tick(cx)) {
                cx.background_executor()
                    .timer(Duration::from_millis(TICK_MS))
                    .await;
            }
        })
        .detach();
    });
    if let Some(path) = socket_path {
        let _ = std::fs::remove_file(path);
    }
}

fn fail(message: &str) -> ! {
    eprintln!("jisuno app: {message}");
    std::process::exit(1);
}

impl AppState {
    fn new(
        start: Instant,
        opts: AppOptions,
        files: Files,
        status: StatusItem,
        menu_rx: mpsc::Receiver<MenuAction>,
        hook_rx: mpsc::Receiver<HookRequest>,
        socket_snapshot: Arc<Mutex<SocketSnapshot>>,
    ) -> Self {
        let now = Instant::now();
        let (to_worker, from_worker) = worker::spawn();
        let (download_tx, download_rx) = mpsc::channel();
        let (fix_tx, fix_rx) = mpsc::channel();
        let (panel_tx, panel_rx) = mpsc::channel();
        let (settings_tx, settings_rx) = mpsc::channel();
        let (setup_tx, setup_rx) = mpsc::channel();
        let hud_queue = files
            .errors
            .values()
            .map(|message| HudState::Problem(Problem::Notice(message.clone())))
            .collect();
        let limit_s = files.settings.dictation_limit_s;
        Self {
            start,
            machine: Arc::new(Mutex::new(HoldMachine::new(config::timing(limit_s)))),
            machine_limit_s: limit_s,
            model_name: model_ref(&files.settings),
            settings: files.settings,
            bindings: files.bindings,
            theme: files.theme,
            config_errors: files.errors,
            watch_rx: crate::watch::spawn_watcher(
                vec![
                    files.dir.settings_path(),
                    files.dir.keybindings_path(),
                    files.dir.theme_path(),
                ],
                Duration::from_millis(500),
            ),
            pending: None,
            capture: None,
            mic_open: false,
            mic_rate: jisuno_audio::audio::TARGET_RATE,
            buffer: Vec::new(),
            heard_speech: false,
            level: 0.0,
            level_history: VecDeque::with_capacity(LEVEL_HISTORY),
            level_history_at: now,
            target: None,
            stream: None,
            stream_seq: 0,
            stream_begun: false,
            partial_in_flight: false,
            last_partial_poll: now,
            resampler: None,
            last_insert: None,
            recent: VecDeque::new(),
            announced_bluetooth: Vec::new(),
            bluetooth_device: None,
            missing_device_note: None,
            // Until the first check: nothing is reported missing.
            model_present: true,
            model_state: ModelState::Unloaded,
            model_gen: 0,
            model_switch_due: false,
            fallback_model: None,
            child_rss_mb: None,
            worker_crash_shown: false,
            last_active: now,
            to_worker,
            from_worker,
            download: None,
            download_tx,
            download_rx,
            download_errors: HashMap::new(),
            remove_notices: HashMap::new(),
            access: Access::new(files.first_run),
            tap_rx: None,
            tap: None,
            tap_error: None,
            tap_capture: Arc::new(AtomicBool::new(false)),
            secure_input: None,
            checked_at: None,
            announced_secure: Vec::new(),
            session_binds: Vec::new(),
            hud: None,
            hud_queue,
            listening: None,
            fix_tx,
            fix_rx,
            status,
            menu_rx,
            panel: None,
            panel_focus_closed_at: None,
            panel_toast: None,
            access_open: false,
            panel_tx,
            panel_rx,
            settings_win: None,
            settings_zoom: 1.0,
            settings_tx,
            settings_rx,
            mic_test: None,
            bench: Bench::new(),
            setup_win: None,
            setup_tx,
            setup_rx,
            windows_drawn_at: now,
            hook_rx,
            socket_snapshot,
            quit_requested: false,
            log_checked_at: now,
            debug_wav: opts.debug_wav,
            debug_pcm: None,
            debug_pos: 0,
            debug_next_at: None,
            debug_hold: opts.debug_hold_ms.map(|ms| {
                let down_at = now + Duration::from_secs(1);
                DebugHold {
                    down_at,
                    up_at: down_at + Duration::from_millis(ms),
                    down: false,
                }
            }),
            debug_open: opts
                .debug_open
                .or(files.first_run.then_some(DebugOpen::Setup)),
        }
    }
}

/// Linux: a second `jisuno app` from the desktop launcher asks the running
/// instance to open Settings and exits 0. The launcher waits for a new window
/// and gives up after 15 s, so a window is what it needs. When no instance
/// answers, this returns and the start goes on.
fn hand_off_to_running_instance() {
    let request = Request::Open {
        window: Window::Settings,
    };
    if ipc::send(&request).is_ok_and(|response| response.ok) {
        std::process::exit(0);
    }
}
