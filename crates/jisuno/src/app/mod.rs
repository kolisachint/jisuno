//! The Jisuno menu bar app: dictation MVP.
//!
//! GPUI is the app runtime (as `jisuno-ui` does): it owns the run loop and
//! the HUD windows. `gpui-pre` 0.3 has no status-item API, so the
//! `NSStatusItem` is created alongside it with objc2 on the main thread,
//! inside the GPUI run closure; menu actions travel back over a channel.
//!
//! One driver owns everything: a 20 ms GPUI timer (`tick`) drains the event
//! tap, the mic, the model worker and the menu, feeds the pure
//! [`HoldMachine`][jisuno_logic::hold] and executes its [`Effect`][];
//! transcription itself runs on a worker thread over full clips
//! (`FullClipDecode`, swappable for the streaming path being built
//! separately). Logging goes to stderr with timestamps; every hold
//! transition and the key-up → text latency are logged so the owner sees
//! real numbers.
//!
//! Standing gaps (dictation MVP): no tones, no live partial text (the
//! Split into a module dir (step 1): `mod.rs` owns startup (`run`) and the
//! key-mapping helpers; `state` owns the data; `worker`, `pipeline`, `hud`,
//! `config`, `model`, `status` own `impl AppState` method groups. No behavior
//! change from the single-file `app.rs`.

pub(crate) mod command;
pub(crate) mod config;
pub(crate) mod hud;
pub(crate) mod model;
pub(crate) mod pipeline;
pub(crate) mod socket;
pub(crate) mod state;
pub(crate) mod status;
pub(crate) mod windows;
pub(crate) mod worker;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc, Mutex,
};
use std::time::{Duration, Instant};

use gpui::{ActivationPolicy, App, AsyncApp, QuitMode};
use jisuno_logic::embedded;
use jisuno_logic::hold::{CapturedKey, HoldKind, HoldMachine, Timing};
use jisuno_logic::keybindings::{self, Command, Key, Keybindings};
use jisuno_logic::settings::{self, ConfigDir, LastGood, Settings};
use jisuno_platform::{
    keys::{Captured, KeyTap, RightKey, ShouldCapture, TapConfig},
    permissions::{self, Pane, PermissionState},
    status_item::StatusItem,
};
use jisuno_ui::hud_model::HudState as UiHud;

use crate::app::command::HookRequest;
use crate::app::config::{mark_tap_down, read_file, stamp};
use crate::app::model::{latency_of, model_id_part, model_ready, model_ref, ModelState};
use crate::app::state::{AppState, Holder, LEVEL_HISTORY, TICK_MS};
use crate::app::worker::worker_main;
use crate::ipc::{self, Request, Window};

/// Launch options for the menu bar app.
#[derive(Debug, Clone, Default)]
pub struct AppOptions {
    /// Substitute this WAV file for the microphone (hidden debug flag).
    pub debug_wav: Option<PathBuf>,
    /// Simulate one internal dictate hold of this many ms, starting ~1 s
    /// after launch (hidden debug flag; bypasses the event tap).
    pub debug_hold_ms: Option<u64>,
    /// Open a window right after launch for screenshots (hidden debug
    /// flag, `JISUNO_DEBUG_OPEN` or `--debug-open`).
    pub debug_open: Option<DebugOpen>,
    /// Open Settings once after launch (`jisuno app --settings`). A first run
    /// shows Welcome instead.
    pub open_settings: bool,
}

/// Which window `--debug-open` opens after launch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(feature = "dev"), allow(dead_code))]
pub enum DebugOpen {
    Popover,
    Settings,
    Welcome,
}

#[cfg(feature = "dev")]
impl DebugOpen {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "popover" => Some(Self::Popover),
            "settings" => Some(Self::Settings),
            "welcome" => Some(Self::Welcome),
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

pub fn run(opts: AppOptions) {
    let start = Instant::now();
    if cfg!(target_os = "linux") {
        hand_off_to_running_instance();
    }
    config::redirect_stderr_to_log();

    let dir = match ConfigDir::resolve() {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("jisuno app: {e:#}");
            std::process::exit(1);
        }
    };
    // First run is a missing settings.json *before* the defaults are written.
    let first_run = !dir.settings_path().exists();
    match dir.ensure_first_run(&embedded::first_run_files()) {
        Ok(written) => {
            for path in written {
                stamp(start, &format!("wrote {}", path.display()));
            }
        }
        Err(e) => {
            eprintln!("jisuno app: first run failed: {e:#}");
            std::process::exit(1);
        }
    }

    let mut settings_holder = Holder {
        current: Settings::default(),
        last_error: None,
    };
    let mut bindings_holder = Holder {
        current: keybindings::parse(embedded::KEYBINDINGS_DEFAULTS).unwrap_or_else(|e| {
            eprintln!("jisuno app: embedded keybindings invalid: {e:?}");
            std::process::exit(1);
        }),
        last_error: None,
    };
    let mut theme_holder = Holder {
        current: jisuno_ui::tokens::ThemeJson::default(),
        last_error: None,
    };

    let (voice_config, voice_error) = command::load_voice_config(&dir);
    let installed_apps = crate::runtime::scan_installed_apps(&crate::runtime::applications_dirs());
    let installed_at = Instant::now();
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let (hook_tx, hook_rx) = mpsc::channel();
    // Settings is the window a launcher waits for. A first run shows Welcome.
    if opts.open_settings && !first_run {
        let _ = hook_tx.send(HookRequest::Open(Window::Settings));
    }

    let mut startup_errors: Vec<UiHud> = Vec::new();
    if let Some(message) = voice_error {
        stamp(start, &format!("config error: {message}"));
        startup_errors.push(UiHud::ConfigError {
            location: String::new(),
            message,
        });
    }
    let reload_configs = |settings_holder: &mut Holder<Settings>,
                          bindings_holder: &mut Holder<Keybindings>,
                          theme_holder: &mut Holder<jisuno_ui::tokens::ThemeJson>,
                          startup_errors: &mut Vec<UiHud>| {
        match read_file(&dir.settings_path()).map(|t| Settings::parse(&t)) {
            Ok(Ok(settings)) => settings_holder.set(settings),
            Ok(Err(d)) => {
                let msg = format!("{d} · using last good config");
                stamp(start, &format!("config error: {msg}"));
                if settings_holder.err(msg.clone()) {
                    startup_errors.push(UiHud::ConfigError {
                        location: String::new(),
                        message: msg,
                    });
                }
            }
            Err(e) => stamp(start, &format!("settings unreadable: {e:#}")),
        }
        match read_file(&dir.keybindings_path()).map(|t| keybindings::parse_with_warnings(&t)) {
            Ok(Ok((bindings, warnings))) => {
                for w in &warnings {
                    stamp(
                        start,
                        &format!(
                            "keybindings warning: keybindings.json:{}: {}",
                            w.line, w.message
                        ),
                    );
                }
                bindings_holder.set(bindings);
            }
            Ok(Err(errors)) => {
                for d in errors {
                    let msg = format!(
                        "keybindings.json:{}: {} · using last good config",
                        d.line, d.message
                    );
                    stamp(start, &format!("config error: {msg}"));
                    if bindings_holder.err(msg.clone()) {
                        startup_errors.push(UiHud::ConfigError {
                            location: String::new(),
                            message: msg,
                        });
                    }
                }
            }
            Err(e) => stamp(start, &format!("keybindings unreadable: {e:#}")),
        }
        match read_file(&dir.theme_path()).map(|t| {
            serde_json::from_str::<serde_json::Value>(&t)
                .map_err(|e| format!("invalid JSON: {e}"))
                .and_then(|v| {
                    jisuno_ui::tokens::ThemeJson::from_value(&v).map_err(|e| format!("{e:#}"))
                })
        }) {
            Ok(Ok(theme)) => theme_holder.set(theme),
            Ok(Err(message)) => {
                let full = format!("theme.json: {message} · using last good config");
                stamp(start, &format!("config error: {full}"));
                if theme_holder.err(full.clone()) {
                    startup_errors.push(UiHud::ConfigError {
                        location: String::new(),
                        message: full,
                    });
                }
            }
            Err(e) => stamp(start, &format!("theme unreadable: {e:#}")),
        }
    };
    reload_configs(
        &mut settings_holder,
        &mut bindings_holder,
        &mut theme_holder,
        &mut startup_errors,
    );

    // Permissions: request what was never asked, then snapshot the rest.
    // With --debug-wav there is no mic use, so never prompt for it.
    let mic_override = opts.debug_wav.is_some();
    let mut missing: Vec<(Pane, UiHud)> = Vec::new();
    let mic = permissions::microphone();
    if !mic_override && mic == PermissionState::NotDetermined {
        // The system prompt blocks until answered, so it must never run on
        // the main thread: the Welcome window and the run loop come up while
        // the prompt is showing, and Welcome's 1 s poll picks up the answer.
        stamp(
            start,
            "microphone: not determined — requesting in background",
        );
        std::thread::spawn(move || match permissions::request_microphone() {
            Ok(state) => stamp(start, &format!("microphone prompt answered: {state:?}")),
            Err(e) => stamp(start, &format!("microphone prompt failed: {e:#}")),
        });
    }
    if !mic_override && permissions::microphone() != PermissionState::Granted {
        stamp(start, "microphone: not granted");
        missing.push((Pane::Microphone, UiHud::MicrophoneOff));
    }
    if permissions::accessibility() != PermissionState::Granted {
        stamp(start, "accessibility: not granted — requesting");
        match permissions::request_accessibility() {
            Ok(true) => stamp(start, "accessibility: granted"),
            _ => {
                stamp(start, "accessibility: not granted");
                missing.push((Pane::Accessibility, UiHud::InsertBlocked));
            }
        }
    }
    match permissions::input_monitoring() {
        PermissionState::NotDetermined | PermissionState::Denied => {
            stamp(start, "input monitoring: prompting");
            let _ = permissions::request_input_monitoring();
            if permissions::input_monitoring() != PermissionState::Granted {
                stamp(start, "input monitoring: not granted");
                if hotkeys_notice_applies() {
                    missing.push((
                        Pane::InputMonitoring,
                        UiHud::ConfigError {
                            location: "permissions".to_string(),
                            message: hotkeys_missing_message().to_string(),
                        },
                    ));
                } else {
                    stamp(
                        start,
                        "hotkeys: not Hyprland, binds not checked (no startup notice)",
                    );
                }
            }
        }
        PermissionState::Granted => {}
    }
    for (_, hud) in &missing {
        startup_errors.push(hud.clone());
    }

    let machine = Arc::new(Mutex::new(HoldMachine::new(Timing {
        dictation_limit_s: u64::from(settings_holder.current.dictation_limit_s),
        ..Timing::default()
    })));
    let (menu_tx, menu_rx) = mpsc::channel();
    let (to_worker, worker_rx) = mpsc::channel();
    let (worker_tx, from_worker) = mpsc::channel();
    std::thread::spawn(move || worker_main(worker_rx, worker_tx));

    let socket_snapshot = Arc::new(Mutex::new(socket::SocketSnapshot {
        model: model_id_part(&model_ref(&settings_holder.current)).to_string(),
        latency_ms: latency_of(&model_ref(&settings_holder.current)),
        state: "unloaded".to_string(),
        rss_mb: None,
        busy: false,
    }));
    let socket_path = match socket::start(socket_snapshot.clone(), hook_tx.clone()) {
        Ok(path) => Some(path),
        Err(e) if e.kind() == std::io::ErrorKind::AddrInUse => {
            if cfg!(target_os = "linux") {
                hand_off_to_running_instance();
            }
            eprintln!("jisuno app: {e}");
            std::process::exit(1);
        }
        Err(e) => {
            stamp(
                start,
                &format!("control socket: {e:#} (continuing without it)"),
            );
            None
        }
    };

    let debug_hold = opts.debug_hold_ms.map(|ms| {
        let down = Instant::now() + Duration::from_millis(1000);
        (down, down + Duration::from_millis(ms), false)
    });

    gpui_platform::application().run(move |cx: &mut App| {
        cx.set_activation_policy(ActivationPolicy::Accessory);
        // The app lives on its status item and tick, not on windows: quitting
        // when the last window closes (GPUI's Linux default) would end it
        // after the first HUD. macOS already defaults to explicit quit.
        cx.set_quit_mode(QuitMode::Explicit);
        if let Err(e) = jisuno_ui::hud_view::load_system_fonts(cx) {
            stamp(start, &format!("system fonts: {e:#}"));
        }
        let status = match StatusItem::new(menu_tx) {
            Ok(status) => status,
            Err(e) => {
                eprintln!("jisuno app: status item failed: {e:#}");
                std::process::exit(1);
            }
        };
        for (pane, _) in &missing {
            status.set_permission(*pane, false);
        }
        status.set_permission(
            Pane::Microphone,
            !missing.iter().any(|(p, _)| *p == Pane::Microphone),
        );
        status.set_permission(
            Pane::Accessibility,
            !missing.iter().any(|(p, _)| *p == Pane::Accessibility),
        );
        status.set_permission(
            Pane::InputMonitoring,
            !missing.iter().any(|(p, _)| *p == Pane::InputMonitoring),
        );

        let tap_config = tap_config_for(&bindings_holder.current, false);
        let machine_w = Arc::clone(&machine);
        let tap_capture = Arc::new(AtomicBool::new(false));
        let tap_capture_w = Arc::clone(&tap_capture);
        let pause_chords = pause_chords_for(&bindings_holder.current);
        let should_capture: ShouldCapture = Arc::new(move |captured: Captured| {
            if tap_capture_w.load(Ordering::SeqCst) {
                return true;
            }
            let machine = machine_w.lock().unwrap_or_else(|e| e.into_inner());
            match captured {
                Captured::Escape => machine.captures(CapturedKey::Escape),
                Captured::Return => machine.captures(CapturedKey::Return),
                Captured::Chord(key) => {
                    !pause_chords.contains(&key) || machine.captures(CapturedKey::Pause)
                }
            }
        });
        let tap_started = if cfg!(target_os = "linux") {
            // Wayland has no global key tap: Hyprland binds run `jisuno ctl`,
            // which reaches the app over the control socket.
            Err(anyhow::anyhow!("hotkeys come from Hyprland binds on Linux"))
        } else {
            KeyTap::start(tap_config, should_capture)
        };
        let (tap, tap_rx) = match tap_started {
            Ok((tap, rx)) => {
                // A running tap is the proof that keys reach the app. The
                // Input Monitoring check can still answer "denied" (a grant
                // made for an earlier build, or a tap allowed through
                // Accessibility), so never warn about it while keys work.
                if missing.iter().any(|(p, _)| *p == Pane::InputMonitoring) {
                    stamp(start, "input monitoring: check says no, but the tap runs");
                    let notice = hotkeys_missing_message();
                    startup_errors.retain(|hud| {
                        !matches!(hud, UiHud::ConfigError { message, .. } if message == notice)
                    });
                    status.set_permission(Pane::InputMonitoring, true);
                }
                (Some(tap), Some(rx))
            }
            Err(e) if cfg!(target_os = "linux") => {
                stamp(start, &format!("no event tap: {e:#}"));
                (None, None)
            }
            Err(e) => {
                stamp(start, &format!("event tap failed: {e:#}"));
                if opts.debug_wav.is_none() && opts.debug_hold_ms.is_none() {
                    // Keys stay paused until the tick's retry gets a tap.
                    mark_tap_down(Instant::now());
                } else {
                    stamp(start, "continuing tapless for the debug run");
                }
                (None, None)
            }
        };

        let settings = settings_holder.current.clone();
        let (popover_tx, popover_rx) = mpsc::channel();
        let (hud_intent_tx, hud_intent_rx) = mpsc::channel();
        let (download_tx, download_rx) = mpsc::channel();
        let (settings_tx, settings_rx) = mpsc::channel();
        let (welcome_tx, welcome_rx) = mpsc::channel();
        let (bench_tx, bench_rx) = mpsc::channel();
        let bench_report = crate::app::windows::load_cached_bench();
        let state = Rc::new(RefCell::new(AppState {
            start,
            machine,
            bindings: bindings_holder.current.clone(),
            settings: settings.clone(),
            last_secure_poll: Instant::now(),
            pending: None,
            capture: None,
            mic_open: false,
            mic_rate: 16_000,
            buffer: Vec::new(),
            heard_speech: false,
            handsfree_vad: None,
            level: 0.0,
            hud: None,
            hud_queue: startup_errors.into_iter().collect(),
            listening: None,
            show_latency: theme_holder.current.show_latency,
            handsfree_armed: false,
            perm_granted: [true, true, true],
            model_present: model_ready(&model_ref(&settings)),
            model_state: ModelState::Unloaded,
            model_gen: 0,
            model_name: model_ref(&settings),
            fallback_model: None,
            stream: None,
            stream_seq: 0,
            stream_begun: false,
            partial_in_flight: false,
            last_partial_poll: Instant::now(),
            partial_text: None,
            resampler: None,
            debug_pcm: None,
            debug_pos: 0,
            debug_next_at: None,
            child_rss_mb: None,
            worker_crash_shown: false,
            last_active: Instant::now(),
            log_checked_at: Instant::now(),
            target: None,
            to_worker,
            from_worker,
            tap_rx,
            tap,
            injected_keys: VecDeque::new(),
            capture_paused: false,
            level_history: VecDeque::with_capacity(LEVEL_HISTORY),
            level_history_at: Instant::now(),
            hud_intent_tx,
            hud_intent_rx,
            session_binds: Vec::new(),
            hyprctl_warned: false,
            menu_rx,
            debug_open: opts.debug_open.or(first_run.then_some(DebugOpen::Welcome)),
            welcome_win: None,
            welcome_tx,
            welcome_rx,
            bench_report,
            bench_error: None,
            bench_running: false,
            bench_tx,
            bench_rx,
            key_capturing: None,
            tap_capture,
            settings_win: None,
            settings_zoom: 1.0,
            popover_focus_closed_at: None,
            settings_tx,
            settings_rx,
            download: None,
            download_tx,
            download_rx,
            download_errors: HashMap::new(),
            remove_notices: HashMap::new(),
            popover: None,
            popover_toast: None,
            popover_tx,
            popover_rx,
            status,
            model_line: String::new(),
            perm_line: [String::new(), String::new(), String::new()],
            recent: VecDeque::with_capacity(5),
            last_insert: None,
            announced_secure: Vec::new(),
            announced_bluetooth: Vec::new(),
            mic_satisfied: mic_override,
            bluetooth_device: None,
            missing_device_note: None,
            secure_now: false,
            last_config_error: None,
            debug_wav: opts.debug_wav,
            debug_hold,
            quit_requested: false,
            voice_config: voice_config.clone(),
            installed_apps,
            installed_at,
            pending_plan: None,
            confirming: None,
            esc_cancel: false,
            cmd_tx,
            cmd_rx,
            hook_tx,
            hook_rx,
            settings_good: LastGood::new(settings.clone()),
            bindings_good: LastGood::new(bindings_holder.current.clone()),
            voice_good: LastGood::new(voice_config.clone()),
            theme_good: LastGood::new(theme_holder.current.clone()),
            socket_snapshot,
            watch_rx: crate::watch::spawn_watcher(
                vec![
                    dir.settings_path(),
                    dir.keybindings_path(),
                    dir.theme_path(),
                    dir.voice_control_path(),
                ],
                std::time::Duration::from_millis(500),
            ),
        }));
        if settings.model_load == settings::ModelLoad::AtLogin {
            state.borrow_mut().start_load(cx, "at-login");
        }
        state.borrow_mut().apply_login_item(cx, settings.login_item);
        let tick_state = Rc::clone(&state);
        cx.spawn(async move |cx: &mut AsyncApp| {
            // The first tick shows any startup errors immediately.
            cx.update(|cx| tick_state.borrow_mut().tick(cx));
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(TICK_MS))
                    .await;
                let quit = cx.update(|cx| tick_state.borrow_mut().tick(cx));
                if quit {
                    break;
                }
            }
        })
        .detach();
    });
    if let Some(path) = socket_path {
        let _ = std::fs::remove_file(path);
    }
}

/// Linux: a second `jisuno app` from the desktop launcher asks the running
/// instance to open Settings and exits 0. The launcher waits for a new window
/// and gives up after 15 s, so a window is what it needs. When no instance
/// answers or the request fails, returns and the caller reports the usual
/// message and exits 1.
fn hand_off_to_running_instance() {
    if let Ok(response) = ipc::send(&Request::Open {
        window: Window::Settings,
    }) {
        if response.ok {
            std::process::exit(0);
        }
    }
}

/// Whether missing hotkeys get the startup notice. Linux can only check the
/// Hyprland binds, so without Hyprland (`HYPRLAND_INSTANCE_SIGNATURE` unset)
/// the check says nothing useful and the startup logs once instead.
fn hotkeys_notice_applies() -> bool {
    !cfg!(target_os = "linux") || std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some()
}

/// The startup HUD line when hotkeys are not wired: macOS needs Input
/// Monitoring, Linux needs the Hyprland binds written.
fn hotkeys_missing_message() -> &'static str {
    if cfg!(target_os = "linux") {
        "Hotkeys are not set up · run jisuno setup hyprland"
    } else {
        "Input Monitoring is off · open System Settings"
    }
}

/// The `voice.pause` chords. The tap reports them always but swallows them
/// only in a hands-free session, so ⌃⌥P reaches other apps otherwise.
pub(crate) fn pause_chords_for(bindings: &Keybindings) -> Vec<Key> {
    bindings
        .bindings
        .iter()
        .filter(|b| !b.hold && matches!(b.command, Command::Pause))
        .map(|b| b.key.clone())
        .collect()
}

pub(crate) fn tap_config_for(bindings: &Keybindings, capturing: bool) -> TapConfig {
    let mut holds = Vec::new();
    let mut chords = Vec::new();
    for binding in &bindings.bindings {
        if binding.hold {
            if let Key::Hold(side) = binding.key {
                holds.push(RightKey::from(side));
            }
        } else if binding.when.is_none() || matches!(binding.command, Command::Pause) {
            // The pause chord is `when: listening` by default, but it must
            // reach the tap during a session: `on_chord` routes it.
            if let Key::Chord { .. } = binding.key {
                chords.push(binding.key.clone());
            }
        }
    }
    if capturing {
        // Keybinding recording: report every chord so the host can feed
        // the next one to `feed_recorded_key` (Esc cancels). Bare keys and
        // every modifier combination are covered; the hold keys stay as-is.
        chords = capture_chords(&chords);
    }
    TapConfig { holds, chords }
}

/// Every reportable chord: the configured ones plus all modifier
/// combinations over every known keycode, so recording catches any press.
fn capture_chords(configured: &[Key]) -> Vec<Key> {
    use jisuno_logic::keybindings::Modifier;
    use jisuno_platform::keys::keycode_name;
    let mut out: Vec<Key> = configured.to_vec();
    let mut seen: HashSet<Key> = configured.iter().cloned().collect();
    let combos: [Vec<Modifier>; 16] = [
        vec![],
        vec![Modifier::Ctrl],
        vec![Modifier::Opt],
        vec![Modifier::Shift],
        vec![Modifier::Cmd],
        vec![Modifier::Ctrl, Modifier::Opt],
        vec![Modifier::Ctrl, Modifier::Shift],
        vec![Modifier::Ctrl, Modifier::Cmd],
        vec![Modifier::Opt, Modifier::Shift],
        vec![Modifier::Opt, Modifier::Cmd],
        vec![Modifier::Shift, Modifier::Cmd],
        vec![Modifier::Ctrl, Modifier::Opt, Modifier::Shift],
        vec![Modifier::Ctrl, Modifier::Opt, Modifier::Cmd],
        vec![Modifier::Ctrl, Modifier::Shift, Modifier::Cmd],
        vec![Modifier::Opt, Modifier::Shift, Modifier::Cmd],
        vec![
            Modifier::Ctrl,
            Modifier::Opt,
            Modifier::Shift,
            Modifier::Cmd,
        ],
    ];
    for code in 0..=255u16 {
        let Some(name) = keycode_name(code) else {
            continue;
        };
        for modifiers in &combos {
            let key = Key::Chord {
                modifiers: modifiers.clone(),
                key: name.to_string(),
            };
            if seen.insert(key.clone()) {
                out.push(key);
            }
        }
    }
    out
}

pub(crate) fn hold_kind_for(bindings: &Keybindings, key: RightKey) -> Option<HoldKind> {
    let wanted = Key::Hold(key.into());
    bindings
        .bindings
        .iter()
        .find(|b| b.hold && b.key == wanted)
        .and_then(|b| match b.command {
            Command::Dictate => Some(HoldKind::Dictate),
            Command::VoiceCommand => Some(HoldKind::Command),
            _ => None,
        })
}

#[cfg(test)]
mod tests {
    use super::{pause_chords_for, tap_config_for};
    use jisuno_logic::embedded;
    use jisuno_logic::keybindings::{self, Command};

    /// The default pause chord is `when: listening`, yet the tap must report
    /// it (the global chord filter skips listening-only bindings otherwise).
    #[test]
    fn tap_reports_listening_only_pause_chord() {
        let bindings = keybindings::parse(embedded::KEYBINDINGS_DEFAULTS).expect("defaults parse");
        let pause = bindings
            .bindings
            .iter()
            .find(|b| b.command == Command::Pause)
            .map(|b| b.key.clone())
            .expect("default bindings include voice.pause");
        assert!(tap_config_for(&bindings, false).chords.contains(&pause));
        assert_eq!(pause_chords_for(&bindings), vec![pause]);
    }
}
