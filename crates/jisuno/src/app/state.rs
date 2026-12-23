//! Shared app state: [`AppState`] and the small value types the other modules
//! pass around. The other modules own its methods, one group each.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::PathBuf;
use std::sync::{atomic::AtomicBool, mpsc, Arc, Mutex};
use std::time::Instant;

use gpui::{AnyWindowHandle, App};
use jisuno_audio::mic::Capture;
use jisuno_logic::hold::{HoldMachine, Input};
use jisuno_logic::keybindings::Keybindings;
use jisuno_logic::settings::Settings;
use jisuno_platform::{
    frontmost::AppInfo,
    keys::{KeyEvent, KeyTap},
    status_item::{MenuAction, StatusItem},
};
use jisuno_ui::hud_model::HudState;
use jisuno_ui::popover_model::{PopoverIntent, RecentItem};
use jisuno_ui::settings_model::SettingsIntent;
use jisuno_ui::setup_model::SetupIntent;
use jisuno_ui::status_model::Fix;
use jisuno_ui::tokens::ThemeJson;

use super::access::Access;
use super::bench::Bench;
use super::model::{ActiveDownload, DownloadEvent, ModelState};
use super::panel::PanelHandle;
use super::settings_window::{MicTest, SettingsHandle};
use super::setup_window::SetupHandle;
use super::socket::{HookRequest, SocketSnapshot};
use super::worker::{FromWorker, ToWorker};
use super::DebugOpen;

/// Where the words of a dictation go: decided at key-down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    App(AppInfo),
    /// The text box of the Setup window, which is in front.
    TryBox,
}

pub(crate) struct PendingTranscribe {
    pub(crate) id: u64,
    pub(crate) key_up: Instant,
    /// `None` means nothing had the focus at key-down.
    pub(crate) target: Option<Target>,
}

pub(crate) struct HudWindow {
    pub(crate) handle: AnyWindowHandle,
    pub(crate) dismiss_at: Option<Instant>,
    pub(crate) sticky: bool,
    /// Where the window was opened (or last moved) and its layout.
    pub(crate) place: HudPlace,
}

/// Where a HUD window goes and how its pill is laid out.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HudPlace {
    /// Top-left corner, GPUI global points.
    pub(crate) origin: (f64, f64),
    pub(crate) layout: jisuno_ui::hud_view::HudLayout,
    /// At an explicit point (mouse or caret), not the notch: Linux opens
    /// the layer surface there instead of top centre.
    pub(crate) free: bool,
}

/// What the overlay shows while the key is down.
pub(crate) struct ListeningUi {
    pub(crate) level: f32,
    pub(crate) loading_since: Option<Instant>,
    pub(crate) countdown_ms: Option<u64>,
    /// The latest live text, `None` before the first words or when
    /// `settings.partials` is off.
    pub(crate) partial: Option<String>,
    /// This hold shows the Bluetooth note (first hold on the device).
    pub(crate) bluetooth_note: bool,
    /// Scores of the latest live text, shown when `settings.hud_confidence`
    /// is on.
    pub(crate) confidence: Option<f32>,
    pub(crate) word_confidence: Vec<f32>,
}

/// A Linux session bind: the `hyprctl` argv that binds a `when` key while
/// Jisuno listens, and the argv that removes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SessionBind {
    pub(crate) bind: Vec<String>,
    pub(crate) unbind: Vec<String>,
}

/// Recent HUD level samples kept for the waveform (oldest first).
pub(crate) const LEVEL_HISTORY: usize = 13;
/// Gap between level history samples, in ms.
pub(crate) const LEVEL_HISTORY_MS: u64 = 100;

/// The last dictation insert that landed: target pid, when, and whether its
/// text ended in whitespace. Feeds the join-space rule in `pipeline.rs`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LastInsert {
    pub(crate) pid: i32,
    pub(crate) at: Instant,
    pub(crate) ends_ws: bool,
}

pub(crate) const TICK_MS: u64 = 20;

pub(crate) struct AppState {
    pub(crate) start: Instant,
    pub(crate) machine: Arc<Mutex<HoldMachine>>,
    /// The dictation limit the machine runs with. A change in settings.json
    /// waits until no dictation runs.
    pub(crate) machine_limit_s: u32,

    // Settings files: the last version of each that parsed, and what is wrong
    // with the file now, by file name.
    pub(crate) settings: Settings,
    pub(crate) bindings: Keybindings,
    pub(crate) theme: ThemeJson,
    pub(crate) config_errors: BTreeMap<&'static str, String>,
    pub(crate) watch_rx: mpsc::Receiver<PathBuf>,

    // The utterance: microphone, stream to the helper, and its answer.
    pub(crate) pending: Option<PendingTranscribe>,
    pub(crate) capture: Option<Capture>,
    pub(crate) mic_open: bool,
    pub(crate) mic_rate: u32,
    /// 16 kHz mono samples accumulated while the stream is not begun (the
    /// cold path decodes this buffer when the load lands).
    pub(crate) buffer: Vec<f32>,
    pub(crate) heard_speech: bool,
    pub(crate) level: f32,
    /// Last `LEVEL_HISTORY` mic levels for the HUD waveform, oldest first.
    pub(crate) level_history: VecDeque<f32>,
    pub(crate) level_history_at: Instant,
    pub(crate) target: Option<Target>,
    /// Streaming utterance against the helper child: `Some` while the mic
    /// is open (or the key-up transcribe is queued). Ids are app-local
    /// (0 is reserved for the worker one-shot path); the machine's
    /// transcribe id travels separately in `ToWorker::Finish.reply`.
    pub(crate) stream: Option<u64>,
    pub(crate) stream_seq: u64,
    /// True once `Begin` went out (warm at mic open, or flushed on Warm).
    /// False while cold: audio only accumulates in `buffer`.
    pub(crate) stream_begun: bool,
    /// A `PartialReq` is waiting for its reply (one at a time).
    pub(crate) partial_in_flight: bool,
    pub(crate) last_partial_poll: Instant,
    /// Incremental 48 kHz -> 16 kHz state for the mic drain (keeps filter
    /// context across chunks; reset on every open).
    pub(crate) resampler: Option<jisuno_audio::audio::StreamingResampler>,
    pub(crate) last_insert: Option<LastInsert>,
    /// The last dictations, newest first, in memory only.
    pub(crate) recent: VecDeque<RecentItem>,
    /// Devices whose Bluetooth note already showed in this run.
    pub(crate) announced_bluetooth: Vec<String>,
    /// The input in use for this utterance when it is Bluetooth.
    pub(crate) bluetooth_device: Option<String>,
    pub(crate) missing_device_note: Option<String>,

    // The model and its helper process.
    /// A model that dictation can run on is on disk.
    pub(crate) model_present: bool,
    pub(crate) model_state: ModelState,
    pub(crate) model_gen: u64,
    pub(crate) model_name: String,
    /// The model changed while a dictation ran: switch once it is over.
    pub(crate) model_switch_due: bool,
    /// The ref loaded in place of `model_name` when the selection is not
    /// downloaded or failed to load (Parakeet v3); `None` uses the selection.
    pub(crate) fallback_model: Option<String>,
    /// Helper child memory in MiB (from the last Warm/Transcript STATUS).
    pub(crate) child_rss_mb: Option<u64>,
    /// The crash notice has been shown since the last successful load.
    pub(crate) worker_crash_shown: bool,
    pub(crate) last_active: Instant,
    pub(crate) to_worker: mpsc::Sender<ToWorker>,
    pub(crate) from_worker: mpsc::Receiver<FromWorker>,
    pub(crate) download: Option<ActiveDownload>,
    pub(crate) download_tx: mpsc::Sender<DownloadEvent>,
    pub(crate) download_rx: mpsc::Receiver<DownloadEvent>,
    /// Why each model's last download failed. Cleared when a download of that
    /// model starts or succeeds.
    pub(crate) download_errors: HashMap<String, String>,
    /// Why the last Remove of each model did not run. Cleared when that
    /// model's download starts or its Remove succeeds.
    pub(crate) remove_notices: HashMap<String, String>,

    // Keys and permissions.
    pub(crate) access: Access,
    pub(crate) tap_rx: Option<mpsc::Receiver<KeyEvent>>,
    pub(crate) tap: Option<KeyTap>,
    /// Why the tap last failed to start.
    pub(crate) tap_error: Option<String>,
    /// The tap thread swallows keys while this is set (recording). Shared
    /// with the `ShouldCapture` closure, which cannot borrow state.
    pub(crate) tap_capture: Arc<AtomicBool>,
    /// The app with an open password field while macOS holds the keys back.
    pub(crate) secure_input: Option<String>,
    /// When the once-a-second checks last ran.
    pub(crate) checked_at: Option<Instant>,
    /// Apps whose password field was already announced in this run.
    pub(crate) announced_secure: Vec<String>,
    /// `hyprctl` binds active while listening (Linux).
    pub(crate) session_binds: Vec<SessionBind>,

    // The overlay.
    pub(crate) hud: Option<HudWindow>,
    pub(crate) hud_queue: VecDeque<HudState>,
    pub(crate) listening: Option<ListeningUi>,
    /// Presses of the overlay's fix button, drained on the tick.
    pub(crate) fix_tx: mpsc::Sender<Fix>,
    pub(crate) fix_rx: mpsc::Receiver<Fix>,

    // The bar item, its panel, and the windows.
    pub(crate) status: StatusItem,
    pub(crate) menu_rx: mpsc::Receiver<MenuAction>,
    pub(crate) panel: Option<PanelHandle>,
    /// When the panel last closed on focus loss: the click on the bar item
    /// that caused it must not reopen it.
    pub(crate) panel_focus_closed_at: Option<Instant>,
    pub(crate) panel_toast: Option<(String, Instant)>,
    pub(crate) access_open: bool,
    pub(crate) panel_tx: mpsc::Sender<PopoverIntent>,
    pub(crate) panel_rx: mpsc::Receiver<PopoverIntent>,
    pub(crate) settings_win: Option<SettingsHandle>,
    /// Settings window zoom (1.0 = 100 %), kept while the app runs so a
    /// reopened window keeps it.
    pub(crate) settings_zoom: f32,
    pub(crate) settings_tx: mpsc::Sender<SettingsIntent>,
    pub(crate) settings_rx: mpsc::Receiver<SettingsIntent>,
    pub(crate) mic_test: Option<MicTest>,
    pub(crate) bench: Bench,
    pub(crate) setup_win: Option<SetupHandle>,
    pub(crate) setup_tx: mpsc::Sender<SetupIntent>,
    pub(crate) setup_rx: mpsc::Receiver<SetupIntent>,
    /// The windows are redrawn from live state at most this often.
    pub(crate) windows_drawn_at: Instant,

    // Other programs, over the control socket.
    pub(crate) hook_rx: mpsc::Receiver<HookRequest>,
    pub(crate) socket_snapshot: Arc<Mutex<SocketSnapshot>>,

    pub(crate) quit_requested: bool,
    pub(crate) log_checked_at: Instant,

    // `dev` builds: a WAV file as the microphone, and a simulated hold.
    pub(crate) debug_wav: Option<PathBuf>,
    /// The whole clip at 16 kHz, fed in 100 ms chunks.
    pub(crate) debug_pcm: Option<Vec<f32>>,
    pub(crate) debug_pos: usize,
    pub(crate) debug_next_at: Option<Instant>,
    pub(crate) debug_hold: Option<DebugHold>,
    pub(crate) debug_open: Option<DebugOpen>,
}

/// A simulated hold of the dictation key (`dev` builds).
#[derive(Debug, Clone, Copy)]
pub(crate) struct DebugHold {
    pub(crate) down_at: Instant,
    pub(crate) up_at: Instant,
    pub(crate) down: bool,
}

impl AppState {
    pub(crate) fn log(&self, msg: &str) {
        super::log::stamp(self.start, msg);
    }

    /// Feed the hold machine and carry out its effects. True when the machine
    /// took the input: a reply it ignores (a stale id, or the transcribe
    /// timeout already fired) must not lead to an insert.
    pub(crate) fn input(&mut self, cx: &mut App, ev: Input, tag: &str) -> bool {
        let effects = self.machine().handle(ev, self.now_ms());
        self.log(&format!("hold {tag} -> {} effect(s)", effects.len()));
        let accepted = !effects.is_empty();
        self.exec_effects(cx, effects);
        accepted
    }

    pub(crate) fn now_ms(&self) -> u64 {
        self.start.elapsed().as_millis() as u64
    }

    pub(crate) fn machine(&self) -> std::sync::MutexGuard<'_, HoldMachine> {
        self.machine.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Dictated text reaches the logs only when `JISUNO_LOG_TEXT=1`; by default
/// logs carry lengths and word counts only.
fn log_full_text() -> bool {
    std::env::var_os("JISUNO_LOG_TEXT").is_some_and(|v| v == "1")
}

/// Log-safe rendering of user speech: the full text with
/// `JISUNO_LOG_TEXT=1`, otherwise `N chars, M words`.
pub(crate) fn text_summary(text: &str) -> String {
    if log_full_text() {
        format!("{text:?}")
    } else {
        format!(
            "{} chars, {} words",
            text.chars().count(),
            text.split_whitespace().count()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{log_full_text, text_summary};

    #[test]
    fn speech_stays_out_of_logs_by_default() {
        let prev = std::env::var_os("JISUNO_LOG_TEXT");
        std::env::remove_var("JISUNO_LOG_TEXT");
        assert!(!log_full_text());
        assert_eq!(text_summary("hello brave world"), "17 chars, 3 words");
        assert_eq!(text_summary(""), "0 chars, 0 words");
        std::env::set_var("JISUNO_LOG_TEXT", "1");
        assert!(log_full_text());
        assert_eq!(text_summary("hello brave world"), "\"hello brave world\"");
        match prev {
            Some(v) => std::env::set_var("JISUNO_LOG_TEXT", v),
            None => std::env::remove_var("JISUNO_LOG_TEXT"),
        }
    }
}
