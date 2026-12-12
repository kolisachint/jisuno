//! Settings window view models (`app-ui.md` §5): one model per pane plus the
//! key-recording flow from `keybindings.md` §9.
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module. The
//! GPUI view (`settings_view`, macOS only) renders [`SettingsModel`] and
//! emits [`SettingsIntent`]s; the app agent hosts it, writes files and feeds
//! updated models back. Key recording works the same way: the view enters
//! recording mode, the host feeds recorded [`Key`]s (from the event tap) to
//! [`feed_recorded_key`], and validation + conflict text come from
//! `jisuno-logic` keybinding APIs.

use jisuno_logic::keybindings::{self, Binding, Command, Key, Keybindings, Platform, When};
use jisuno_logic::voice_control::{CommandDef, Config, WindowDef};

/// The bindings-file path the Linux Keybindings pane shows in samples
/// (`~` for `$HOME`). Bare — the view adds `source = ` on stock Hyprland.
const HYPRLAND_PATH_SAMPLE: &str = "~/.config/hypr/jisuno.conf";

/// The eight Settings panes (§5), in sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pane {
    General,
    Audio,
    Model,
    Keybindings,
    Commands,
    Appearance,
    Performance,
    Files,
}

impl Pane {
    pub fn all() -> [Pane; 8] {
        [
            Pane::General,
            Pane::Audio,
            Pane::Model,
            Pane::Keybindings,
            Pane::Commands,
            Pane::Appearance,
            Pane::Performance,
            Pane::Files,
        ]
    }

    pub fn title(self) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Audio => "Audio",
            Pane::Model => "Model",
            Pane::Keybindings => "Keybindings",
            Pane::Commands => "Commands",
            Pane::Appearance => "Appearance",
            Pane::Performance => "Performance",
            Pane::Files => "Files",
        }
    }
}

/// General pane: `settings.json` keys (§5 table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralModel {
    pub hud: String,
    pub sounds: bool,
    pub partials: bool,
    /// `hud_confidence`: the confidence badge and low-confidence word marks.
    pub hud_confidence: bool,
    pub insert: String,
    pub insert_type_apps: Vec<String>,
    pub restore_clipboard: bool,
    pub dictation_limit_s: u32,
    pub hands_free_silence_ms: u32,
    pub login_item: bool,
    /// Entries in the personal dictionary (`dictionary`).
    pub dictionary_words: usize,
}

impl Default for GeneralModel {
    fn default() -> Self {
        Self {
            hud: "caret".into(),
            sounds: true,
            partials: true,
            hud_confidence: true,
            insert: "paste".into(),
            insert_type_apps: Vec::new(),
            restore_clipboard: true,
            dictation_limit_s: 120,
            hands_free_silence_ms: 500,
            login_item: false,
            dictionary_words: 0,
        }
    }
}

/// Audio pane: device picker plus the Bluetooth warning (§5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioModel {
    /// `settings.json` `input_device`; `system` is the system input.
    pub input_device: String,
    /// Connected devices, system input first.
    pub devices: Vec<String>,
    /// Whether the level-meter test is running (host-owned audio).
    pub testing_mic: bool,
}

impl AudioModel {
    /// The Bluetooth warning, shown for Bluetooth inputs (§5).
    pub fn bluetooth_warning(&self) -> Option<&'static str> {
        if self.input_device.to_lowercase().contains("bluetooth") {
            Some("Bluetooth input: audio is compressed and latency is higher. Use the built-in microphone for dictation.")
        } else {
            None
        }
    }

    /// The missing-device note (H17), when the named device is not connected.
    pub fn missing_device_note(&self) -> Option<String> {
        self.input_device
            .strip_suffix(" (not connected)")
            .map(|name| format!("Mic \"{name}\" not found · using system input"))
    }
}

/// The speech models offered on the Model pane. V3 is the default (~650 MB,
/// multilingual); V2 is English-only and optional; Nemotron is the cache-aware
/// streaming model, which adds the latency card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModelId {
    V3,
    V2,
    NemotronStreamingInt8,
}

impl ModelId {
    /// Every model, in card order.
    pub const ALL: [ModelId; 3] = [ModelId::V3, ModelId::V2, ModelId::NemotronStreamingInt8];

    pub fn file_id(self) -> &'static str {
        match self {
            ModelId::V3 => "parakeet-tdt-0.6b-v3-int8",
            ModelId::V2 => "parakeet-tdt-0.6b-v2-int8",
            ModelId::NemotronStreamingInt8 => "nemotron-speech-streaming-en-0.6b-int8",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ModelId::V3 => "Parakeet TDT 0.6B v3, int8",
            ModelId::V2 => "Parakeet TDT 0.6B v2, int8",
            ModelId::NemotronStreamingInt8 => "Nemotron Speech Streaming 0.6B, int8",
        }
    }

    pub fn note(self) -> &'static str {
        match self {
            ModelId::V3 => "default · multilingual · ~650 MB",
            ModelId::V2 => "English only · optional download",
            ModelId::NemotronStreamingInt8 => "streaming · English · cache-aware",
        }
    }

    /// The card title (LABEL, semibold).
    pub fn name(self) -> &'static str {
        match self {
            ModelId::V3 => "Parakeet TDT 0.6B v3",
            ModelId::V2 => "Parakeet TDT 0.6B v2",
            ModelId::NemotronStreamingInt8 => "Nemotron Speech Streaming 0.6B",
        }
    }

    /// Short name for the sidebar model line.
    pub fn short_name(self) -> &'static str {
        match self {
            ModelId::V3 => "Parakeet v3",
            ModelId::V2 => "Parakeet v2",
            ModelId::NemotronStreamingInt8 => "Nemotron streaming",
        }
    }

    /// One-line card description (CAPTION, soft).
    pub fn description(self) -> &'static str {
        match self {
            ModelId::V3 => "Multilingual dictation model and the default for most languages.",
            ModelId::V2 => "English-only dictation model. Optional download.",
            ModelId::NemotronStreamingInt8 => {
                "Cache-aware streaming: words appear while you speak. Latency is set below."
            }
        }
    }

    /// The registry id of a model: the `model` key in settings.json.
    pub fn from_file_id(file_id: &str) -> Option<ModelId> {
        ModelId::ALL.into_iter().find(|id| id.file_id() == file_id)
    }

    /// Trait badges in card order. The licence badge follows (from [`ModelFacts`]).
    pub fn badges(self) -> Vec<&'static str> {
        match self {
            ModelId::V3 => vec!["Default", "25 languages"],
            ModelId::V2 => vec!["English"],
            ModelId::NemotronStreamingInt8 => vec!["Streaming", "English"],
        }
    }

    /// Whether the model streams with a latency setting (shows the latency card).
    pub fn is_cache_aware(self) -> bool {
        matches!(self, ModelId::NemotronStreamingInt8)
    }
}

/// Registry facts for one model card. The host reads them from
/// `jisuno_asr::setup` (`Model::total_size`, `ModelInfo::licence`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelFacts {
    pub id: ModelId,
    /// Pinned download size in bytes (`Model::total_size`).
    pub size_bytes: u64,
    /// Licence badge text, e.g. `CC-BY-4.0` or `NVIDIA OML`.
    pub licence: String,
}

impl ModelFacts {
    /// The registry values at the time of writing, for samples and galleries.
    pub fn sample(id: ModelId) -> Self {
        let (size_bytes, licence) = match id {
            ModelId::V3 => (670_619_706, "CC-BY-4.0"),
            ModelId::V2 => (661_331_448, "CC-BY-4.0"),
            ModelId::NemotronStreamingInt8 => (1_046_798_438, "NVIDIA OML"),
        };
        Self {
            id,
            size_bytes,
            licence: licence.into(),
        }
    }

    /// Sample facts for every model, in card order.
    pub fn samples() -> Vec<ModelFacts> {
        ModelId::ALL.into_iter().map(Self::sample).collect()
    }
}

/// The size badge: `~671 MB`, or `~1.0 GB` from a gigabyte.
pub fn size_text(bytes: u64) -> String {
    if bytes >= 1_000_000_000 {
        format!("~{:.1} GB", bytes as f64 / 1e9)
    } else {
        format!("~{} MB", (bytes as f64 / 1e6).round() as u64)
    }
}

/// Splits a `ModelRef` string (`id` or `id@ms`, as the app keeps it) into its
/// card model and latency. An unknown id gives `None`.
pub fn split_model_ref(name: &str) -> (Option<ModelId>, Option<u32>) {
    let (id, latency) = match name.split_once('@') {
        Some((id, ms)) => (id, ms.parse().ok()),
        None => (name, None),
    };
    (ModelId::from_file_id(id), latency)
}

/// `text · 560 ms` when a latency is set, `text` otherwise.
pub fn with_latency(text: &str, latency: Option<u32>) -> String {
    match latency {
        Some(ms) => format!("{text} · {ms} ms"),
        None => text.to_string(),
    }
}

/// The short model name for the sidebar and the menu bar: `Parakeet v3`,
/// `Nemotron streaming · 560 ms`. An unknown id shows as it is.
pub fn short_model_label(name: &str) -> String {
    match split_model_ref(name) {
        (Some(id), latency) => with_latency(id.short_name(), latency),
        (None, _) => name.to_string(),
    }
}

/// Whether a model file is on disk and whether it is in memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardStatus {
    Loaded,
    Downloaded,
    NotDownloaded,
}

impl CardStatus {
    pub fn label(self) -> &'static str {
        match self {
            CardStatus::Loaded => "Loaded",
            CardStatus::Downloaded => "Downloaded",
            CardStatus::NotDownloaded => "Not downloaded",
        }
    }
}

/// The action button on a model card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    /// Fetch the file (`DownloadModel`).
    Download,
    /// Make this model the selected one (`SelectModel`).
    Use,
    /// Delete the file of the selected model (`RemoveModel`).
    Remove,
    /// Stop the running download (`CancelDownload`).
    Cancel,
    /// A cancel is sent and the download thread has not exited yet. Disabled.
    Cancelling,
}

impl CardAction {
    /// The button copy (`app-ui.md` §5).
    pub fn label(self) -> &'static str {
        match self {
            CardAction::Download => "Download",
            CardAction::Use => "Use",
            CardAction::Remove => "Remove",
            CardAction::Cancel => "Cancel",
            CardAction::Cancelling => "Cancelling…",
        }
    }
}

/// A model's download as its card shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CardDownload {
    #[default]
    Idle,
    /// Running, at this percent.
    Running(u32),
    /// Cancel requested; the thread is still winding down.
    Cancelling,
    /// Another model is downloading, so this one cannot start.
    Other,
}

impl CardDownload {
    /// The progress line while a download runs: `Downloading 42%`, or
    /// `Cancelling…` until its thread exits.
    pub fn progress_line(self) -> Option<String> {
        match self {
            CardDownload::Running(percent) => Some(format!("Downloading {percent}%")),
            CardDownload::Cancelling => Some("Cancelling…".into()),
            CardDownload::Idle | CardDownload::Other => None,
        }
    }
}

/// One selectable model card on the Model pane (`spec-ui.md` B).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCard {
    pub id: ModelId,
    pub name: String,
    pub description: String,
    /// Trait badges, in order (`Default`, `Streaming`, `English`, licence).
    pub badges: Vec<String>,
    pub size_label: String,
    pub status: CardStatus,
    pub selected: bool,
    pub download: CardDownload,
    /// The reason the last download failed, cleared when a new one starts.
    pub error: Option<String>,
    /// Why the last Remove did not run, shown under the card.
    pub notice: Option<String>,
}

impl ModelCard {
    /// The card for `facts.id` when `selected` is the chosen model, with the
    /// host's `status` for this model's file and memory state.
    pub fn new(facts: &ModelFacts, selected: ModelId, status: CardStatus) -> Self {
        let id = facts.id;
        let mut badges: Vec<String> = id.badges().into_iter().map(str::to_string).collect();
        badges.push(facts.licence.clone());
        Self {
            id,
            name: id.name().into(),
            description: id.description().into(),
            badges,
            size_label: size_text(facts.size_bytes),
            status,
            selected: id == selected,
            download: CardDownload::Idle,
            error: None,
            notice: None,
        }
    }

    /// The action button: stop a running download, download a missing file,
    /// delete the selected model's file, or select a downloaded one.
    pub fn action(&self) -> CardAction {
        match self.download {
            CardDownload::Running(_) => CardAction::Cancel,
            CardDownload::Cancelling => CardAction::Cancelling,
            CardDownload::Idle | CardDownload::Other => match self.status {
                CardStatus::NotDownloaded => CardAction::Download,
                CardStatus::Downloaded | CardStatus::Loaded if self.selected => CardAction::Remove,
                CardStatus::Downloaded | CardStatus::Loaded => CardAction::Use,
            },
        }
    }

    /// Whether the action button is live. A Download waits while another
    /// model downloads; a Cancelling button is never live.
    pub fn action_enabled(&self) -> bool {
        match self.action() {
            CardAction::Download => self.download == CardDownload::Idle,
            CardAction::Cancelling => false,
            CardAction::Use | CardAction::Remove | CardAction::Cancel => true,
        }
    }

    /// The progress line while a download runs (see [`CardDownload::progress_line`]).
    pub fn progress_line(&self) -> Option<String> {
        self.download.progress_line()
    }

    /// The failure line of the last download: `Download failed: <reason>`.
    /// A user cancel records no error, so it shows nothing.
    pub fn failure_line(&self) -> Option<String> {
        match (self.download, &self.error) {
            (CardDownload::Idle | CardDownload::Other, Some(error)) => {
                Some(format!("Download failed: {error}"))
            }
            _ => None,
        }
    }
}

/// Chunk sizes the Nemotron model supports. The registry's `latencies_ms`
/// (`jisuno_asr::setup`) and `jisuno-logic` `MODEL_LATENCIES_MS` must match.
pub const NEMOTRON_LATENCIES_MS: [u32; 4] = [80, 160, 560, 1120];

/// WER in percent at each of [`NEMOTRON_LATENCIES_MS`] (NVIDIA model card).
const NEMOTRON_WER: [f32; 4] = [8.4, 7.7, 7.1, 6.9];

/// The streaming latency card (cache-aware models only): the options, the
/// chosen one, and the WER measured at each option (`spec-ui.md` B).
#[derive(Debug, Clone, PartialEq)]
pub struct LatencyModel {
    pub options_ms: Vec<u32>,
    pub selected_ms: u32,
    /// WER in percent, one per option, in `options_ms` order.
    pub wer: Vec<f32>,
}

impl LatencyModel {
    /// The Nemotron streaming card with `selected_ms` chosen.
    pub fn nemotron(selected_ms: u32) -> Self {
        Self {
            options_ms: NEMOTRON_LATENCIES_MS.to_vec(),
            selected_ms,
            wer: NEMOTRON_WER.to_vec(),
        }
    }

    /// The card caption: the trade-off and the WER per option.
    pub fn caption(&self) -> String {
        let wer = self
            .wer
            .iter()
            .map(|w| format!("{w:.1}"))
            .collect::<Vec<_>>()
            .join(" / ");
        format!(
            "Lower latency shows words sooner; higher is more accurate. WER {wer} % (NVIDIA model card)."
        )
    }

    /// Segment labels, e.g. `80 ms`.
    pub fn segment_labels(&self) -> Vec<String> {
        self.options_ms
            .iter()
            .map(|ms| format!("{ms} ms"))
            .collect()
    }
}

/// Model pane: selection, state line, load policy, idle unload, and the
/// model cards with the optional latency card.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelPaneModel {
    pub selected: ModelId,
    /// Whether the selected model's file is downloaded.
    pub downloaded: bool,
    /// Whether the model is in memory.
    pub warm: bool,
    /// Whether a load is running.
    pub loading: bool,
    /// The selected model's download.
    pub download: CardDownload,
    pub load_policy: String,
    pub unload_after_idle_min: u32,
    /// One card per model, in registry order (`Model::all()`).
    pub cards: Vec<ModelCard>,
    /// Shown only when the selected model is cache-aware.
    pub latency: Option<LatencyModel>,
}

impl ModelPaneModel {
    /// Cards for every model in `facts`, with `status_of` giving each model's status.
    pub fn cards_for(
        selected: ModelId,
        facts: &[ModelFacts],
        status_of: impl Fn(ModelId) -> CardStatus,
    ) -> Vec<ModelCard> {
        facts
            .iter()
            .map(|f| ModelCard::new(f, selected, status_of(f.id)))
            .collect()
    }

    /// The Model pane's latency card, when the selected model streams.
    pub fn latency_for(selected: ModelId, latency: LatencyModel) -> Option<LatencyModel> {
        selected.is_cache_aware().then_some(latency)
    }

    /// The sidebar model line: `Parakeet v3 · loaded`, or
    /// `Nemotron streaming · 560 ms · loaded` for a cache-aware model.
    pub fn sidebar_line(&self) -> String {
        let (name, state) = self.sidebar_parts();
        format!("{name} · {state}")
    }

    /// The sidebar's two lines: the model name (with its latency) and the state.
    pub fn sidebar_parts(&self) -> (String, &'static str) {
        let state = if self.warm {
            "loaded"
        } else if self.downloaded {
            "downloaded"
        } else {
            "not downloaded"
        };
        let name = with_latency(
            self.selected.short_name(),
            self.latency.as_ref().map(|latency| latency.selected_ms),
        );
        (name, state)
    }

    /// The state line copy (§5 prototype): download progress, presence,
    /// then memory state.
    pub fn state_line(&self) -> String {
        if let Some(progress) = self.download.progress_line() {
            return progress;
        }
        if !self.downloaded {
            return "Not downloaded".into();
        }
        if self.warm {
            "Downloaded, loaded (warm)".into()
        } else if self.loading {
            "Downloaded, loading".into()
        } else {
            "Downloaded, not loaded".into()
        }
    }
}

/// One Keybindings row: every command in `keybindings.md` §10 is listed; a
/// command without a binding shows `Not set` (§5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeybindingRow {
    pub command: Command,
    pub key: Option<Key>,
    pub when: Option<When>,
    pub hold: bool,
}

impl KeybindingRow {
    /// The key cell copy: the display form, or `Not set`.
    pub fn key_display(&self) -> String {
        self.key
            .as_ref()
            .map(Key::display)
            .unwrap_or_else(|| "Not set".into())
    }

    /// The When cell copy: the context, or `-` for none recorded.
    pub fn when_display(&self) -> &'static str {
        match self.when {
            Some(When::Listening) => "listening",
            Some(When::Confirming) => "confirming",
            None => "global",
        }
    }

    /// Build the rows from a validated [`Keybindings`]: one row per bindable
    /// command, in `keybindings.md` §10 order.
    pub fn all_from(bindings: &Keybindings) -> Vec<KeybindingRow> {
        const ORDER: [Command; 10] = [
            Command::Dictate,
            Command::VoiceCommand,
            Command::Warm,
            Command::HandsFreeToggle,
            Command::Pause,
            Command::Cancel,
            Command::Confirm,
            Command::Settings,
            Command::Unload,
            Command::Menu,
        ];
        // `voice.cancel` has two bindings (listening + confirming); every
        // other command has at most one.
        let mut rows = Vec::new();
        for command in ORDER {
            let mut found: Vec<&Binding> = bindings
                .bindings
                .iter()
                .filter(|b| b.command == command)
                .collect();
            found.sort_by_key(|b| b.when.map(|w| w as u8));
            if found.is_empty() {
                rows.push(KeybindingRow {
                    command,
                    key: None,
                    when: None,
                    hold: false,
                });
            } else {
                for binding in found {
                    rows.push(KeybindingRow {
                        command,
                        key: Some(binding.key.clone()),
                        when: binding.when,
                        hold: binding.hold,
                    });
                }
            }
        }
        rows
    }
}

/// The in-progress key recording (`keybindings.md` §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub command: Command,
    pub when: Option<When>,
    /// The live display form (`Press keys…` until the first key).
    pub live_display: String,
}

/// What feeding a recorded key produced (§9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOutcome {
    /// Still recording (a lone modifier so far): keep showing `live_display`.
    Pending,
    /// Saved. A common-shortcut warning may ride along (still saved, §8).
    Saved { warning: Option<String> },
    /// Clashes with another binding: show `Taken by <command> (<when>)`
    /// with Replace/Cancel.
    Conflict {
        taken_by: Command,
        when: Option<When>,
    },
    /// Rejected: the §7 message, shown inline under the row.
    Error(String),
}

/// Feed one recorded [`Key`] from the host's event tap into a recording.
/// Esc alone (no modifiers) cancels and keeps the old binding (§9).
pub fn feed_recorded_key(model: &mut SettingsModel, key: Key) -> RecordOutcome {
    let recording = match &model.recording {
        Some(recording) => recording.clone(),
        None => return RecordOutcome::Error("no recording in progress".into()),
    };
    // Esc alone cancels the recording; the old binding stays (§9).
    if matches!(
        &key,
        Key::Chord { modifiers, key } if modifiers.is_empty() && key == "escape"
    ) {
        model.recording = None;
        return RecordOutcome::Error("cancelled".into());
    }
    let binding = Binding {
        key: key.clone(),
        hold: matches!(key, Key::Hold(_)),
        when: recording.when,
        command: recording.command,
    };
    let errors = keybindings::validate_binding(&binding);
    if let Some(first) = errors.iter().find(|d| d.is_error()) {
        model.recording = None;
        model.keybinding_error = Some((recording.command, first.message.clone()));
        return RecordOutcome::Error(first.message.clone());
    }
    let current = model.bindings();
    if let Some(other) = current.conflict(&binding.key, binding.when) {
        if other.command != recording.command {
            model.recording = Some(Recording {
                live_display: key.display(),
                ..recording
            });
            model.pending_conflict = Some(PendingConflict {
                key: key.clone(),
                when: recording.when,
                taken_by: other.command,
            });
            return RecordOutcome::Conflict {
                taken_by: other.command,
                when: other.when,
            };
        }
    }
    let warning = common_shortcut_warning(&binding);
    model.apply_binding(binding);
    model.recording = None;
    model.pending_conflict = None;
    model.keybinding_error = None;
    if warning.is_some() {
        model.keybinding_warning = Some((recording.command, warning.clone().unwrap()));
    }
    RecordOutcome::Saved { warning }
}

/// A shown conflict: `Taken by <command> (<when>)` with Replace/Cancel (§9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingConflict {
    pub key: Key,
    pub when: Option<When>,
    pub taken_by: Command,
}

impl PendingConflict {
    /// The inline conflict copy (§9).
    pub fn taken_by_line(&self) -> String {
        let when = self.taken_by_when().unwrap_or("global");
        format!("Taken by {} ({})", self.taken_by.id(), when)
    }

    fn taken_by_when(&self) -> Option<&'static str> {
        match self.when {
            Some(When::Listening) => Some("listening"),
            Some(When::Confirming) => Some("confirming"),
            None => None,
        }
    }
}

/// The common-shortcut warning (§8) via the public parse API: a synthesized
/// single-binding file keeps the known-list check in `jisuno-logic`.
fn common_shortcut_warning(binding: &Binding) -> Option<String> {
    let when = match binding.when {
        Some(When::Listening) => ", \"when\": \"listening\"",
        Some(When::Confirming) => ", \"when\": \"confirming\"",
        None => "",
    };
    let hold = if binding.hold { ", \"hold\": true" } else { "" };
    let text = format!(
        "{{\"bindings\": [{{\"key\": \"{}\", \"command\": \"{}\"{}{}}}]}}",
        binding.key.file(),
        binding.command.id(),
        hold,
        when
    );
    match keybindings::parse_with_warnings(&text) {
        Ok((_, warnings)) => warnings.into_iter().map(|d| d.message).next(),
        Err(_) => None,
    }
}

/// One Commands row: a readable view over a [`CommandDef`] (read-only, §5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandRow {
    pub say: Vec<String>,
    pub steps: String,
    pub confirm: bool,
    pub agent: bool,
}

impl CommandRow {
    pub fn of(command: &CommandDef) -> Self {
        let steps = command
            .steps
            .iter()
            .map(|step| {
                serde_json::to_value(step)
                    .ok()
                    .and_then(|v| {
                        let do_ = v.get("do")?.as_str()?.to_string();
                        let mut args: Vec<String> = v
                            .as_object()?
                            .iter()
                            .filter(|(k, _)| *k != "do")
                            .map(|(_, v)| {
                                v.as_str()
                                    .map(str::to_string)
                                    .unwrap_or_else(|| v.to_string())
                            })
                            .collect();
                        args.sort();
                        args.insert(0, do_);
                        Some(args.join(" "))
                    })
                    .unwrap_or_else(|| "?".into())
            })
            .collect::<Vec<_>>()
            .join(" → ");
        Self {
            say: command.say.clone(),
            steps,
            confirm: command.confirm,
            agent: command.agent,
        }
    }
}

/// One workspace window row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceRow {
    pub workspace: String,
    pub app: String,
    pub opens: String,
    pub place: String,
}

impl WorkspaceRow {
    pub fn of(workspace: &str, window: &WindowDef) -> Self {
        Self {
            workspace: workspace.to_string(),
            app: window.app.clone(),
            opens: window
                .run
                .clone()
                .or_else(|| window.open.clone())
                .unwrap_or_default(),
            place: window.place.as_str().to_string(),
        }
    }
}

/// Split a validated [`Config`] into built-in and agent-added rows
/// (`voice-control.md` §8: agent-added commands show separately).
pub fn command_rows(config: &Config) -> (Vec<CommandRow>, Vec<CommandRow>) {
    let mut builtin = Vec::new();
    let mut agent = Vec::new();
    for command in &config.commands {
        let row = CommandRow::of(command);
        if command.agent {
            agent.push(row);
        } else {
            builtin.push(row);
        }
    }
    (builtin, agent)
}

/// Appearance pane: `theme.json` keys (§5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceModel {
    pub name: String,
    pub appearance: String,
    pub accent_dictate: String,
    pub accent_command: String,
    pub hud_style: String,
    pub show_latency: bool,
}

impl Default for AppearanceModel {
    fn default() -> Self {
        Self {
            name: "jisuno-dark".into(),
            appearance: "system".into(),
            accent_dictate: "#8b5cf6".into(),
            accent_command: "#06b6d4".into(),
            hud_style: "island".into(),
            show_latency: false,
        }
    }
}

impl AppearanceModel {
    /// Validate an accent field: `#rrggbb`, lowercase (§5).
    pub fn accent_error(field: &str, value: &str) -> Option<String> {
        let hex = value.strip_prefix('#').unwrap_or("");
        if value.starts_with('#')
            && hex.len() == 6
            && hex.chars().all(|c| c.is_ascii_hexdigit())
            && value == value.to_lowercase()
        {
            None
        } else {
            Some(format!("{field} must be #rrggbb (lowercase)"))
        }
    }
}

/// One Performance row: the metric, its target and the measured value.
/// Values come from `jisuno-bench`; unmeasured rows show `not measured`
/// (never simulated numbers, §5.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerfRow {
    pub metric: &'static str,
    pub target: &'static str,
    pub measured: Option<String>,
}

impl PerfRow {
    pub fn measured_display(&self) -> &str {
        self.measured.as_deref().unwrap_or("not measured")
    }
}

/// The Performance table (`jisuno.md` §6.1, `app-ui.md` §5.2).
pub fn performance_rows(measured: &[Option<String>; 12]) -> Vec<PerfRow> {
    const ROWS: [(&str, &str); 12] = [
        ("Key-up → text, warm, 5 s clip", "≤ 150 ms"),
        ("Tail flush", "≤ 15 ms"),
        ("Final decode, 5 s clip", "≤ 100 ms"),
        ("Post-process", "≤ 2 ms"),
        ("Insert (paste + clipboard restore)", "≤ 10 ms"),
        ("Key-up → text, cold", "no target set"),
        ("Warm decode, 2 s / 15 s clips", "no target set"),
        ("Cold load", "≤ 1.5 s"),
        ("Memory, warm", "< 1.2 GB"),
        ("Memory, unloaded", "< 60 MB"),
        ("Idle CPU", "no target set"),
        ("WER, LibriSpeech test-clean / own set", "no target set"),
    ];
    ROWS.into_iter()
        .zip(measured.iter())
        .map(|((metric, target), measured)| PerfRow {
            metric,
            target,
            measured: measured.clone(),
        })
        .collect()
}

/// PASS/FAIL for a measured row against its target: `None` while unmeasured.
pub fn perf_pass(row: &PerfRow) -> Option<bool> {
    None.or_else(|| perf_pass_value(row))
}

fn perf_pass_value(_row: &PerfRow) -> Option<bool> {
    // No parsing of bench output yet: the host reports PASS/FAIL per row via
    // `PerfRow` extensions when `jisuno bench` gains machine-readable output.
    None
}

/// One Files row: name, path under `~/.config/jisuno/`, status and the last
/// error line for `Copy error` (§5, §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub name: &'static str,
    pub path: String,
    /// The §8 error copy (`<file>:<line>: <message> · using last good
    /// config`); `None` means `OK`.
    pub error: Option<String>,
}

impl FileRow {
    pub fn status(&self) -> &'static str {
        if self.error.is_some() {
            "Error"
        } else {
            "OK"
        }
    }
}

/// The four config files plus the schemas folder (§5).
pub fn file_rows(config_dir: &str, errors: &[(&'static str, String)]) -> Vec<FileRow> {
    const NAMES: [&str; 4] = [
        "settings.json",
        "keybindings.json",
        "theme.json",
        "voice-control-config.json",
    ];
    NAMES
        .into_iter()
        .map(|name| FileRow {
            name,
            path: format!("{config_dir}/{name}"),
            error: errors
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, message)| message.clone()),
        })
        .collect()
}

/// The Settings window model: the selected pane plus one sub-model per pane.
/// The host fills it from the config files and writes back through intents.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsModel {
    pub pane: Pane,
    /// App version for the sidebar header, e.g. `0.4.2`.
    pub version: String,
    pub general: GeneralModel,
    pub audio: AudioModel,
    pub model: ModelPaneModel,
    /// Current binding rows (one per command, `voice.cancel` twice).
    pub keybinding_rows: Vec<KeybindingRow>,
    pub recording: Option<Recording>,
    pub pending_conflict: Option<PendingConflict>,
    /// Inline §7 error under the failing row: (command id, message).
    pub keybinding_error: Option<(Command, String)>,
    /// Saved-with-warning notice: (command id, warning).
    pub keybinding_warning: Option<(Command, String)>,
    pub builtin_commands: Vec<CommandRow>,
    pub agent_commands: Vec<CommandRow>,
    pub workspaces: Vec<WorkspaceRow>,
    pub appearance: AppearanceModel,
    pub perf: Vec<PerfRow>,
    /// `jisuno-bench` is running (host-owned).
    pub bench_running: bool,
    pub files: Vec<FileRow>,
    /// The platform the Keybindings pane is for. Linux (Hyprland) shows the
    /// table read-only with the Hyprland config write.
    pub platform: Platform,
    /// Linux: the bindings file exists (`jisuno.conf`, or `shortcuts.lua`
    /// on Omarchy).
    pub hyprland_conf_written: bool,
    /// Linux: the bindings-file path, `~` for `$HOME`
    /// (`hypr/jisuno.conf`, or `jisuno/shortcuts.lua` on Omarchy). Bare —
    /// the view adds `source = ` on stock Hyprland, and Copy copies the
    /// shown string.
    pub hyprland_source: String,
    /// Linux: the caption under the bindings row.
    pub hyprland_source_detail: String,
    /// Linux: the Omarchy lua layout is in use (binds live in `shortcuts.lua`).
    pub hyprland_omarchy: bool,
    /// Window zoom (1.0 = 100 %). The host scales the window's rem size by
    /// it, and every Settings length is in rems, so the whole view scales.
    pub zoom: f32,
}

impl SettingsModel {
    /// Rebuild the [`Keybindings`] the rows describe, for conflict checks.
    pub fn bindings(&self) -> Keybindings {
        Keybindings {
            bindings: self
                .keybinding_rows
                .iter()
                .filter_map(|row| {
                    row.key.clone().map(|key| Binding {
                        key,
                        hold: row.hold,
                        when: row.when,
                        command: row.command,
                    })
                })
                .collect(),
        }
    }

    /// Apply a validated binding: set the row, clearing any other row that
    /// held the same key+when (Replace semantics, §9).
    fn apply_binding(&mut self, binding: Binding) {
        self.keybinding_rows.retain(|row| {
            !(row.command != binding.command
                && row.key.as_ref() == Some(&binding.key)
                && row.when == binding.when)
        });
        if let Some(row) = self
            .keybinding_rows
            .iter_mut()
            .find(|row| row.command == binding.command && row.when == binding.when)
        {
            row.key = Some(binding.key);
            row.hold = binding.hold;
        } else {
            self.keybinding_rows.push(KeybindingRow {
                command: binding.command,
                key: Some(binding.key),
                when: binding.when,
                hold: binding.hold,
            });
        }
    }

    /// The Linux mono row, also the Copy target: the `source = …` line on
    /// stock Hyprland, the bare path on Omarchy (it loads itself —
    /// nothing to paste, and no suffix to leak into the clipboard).
    pub fn hyprland_source_display(&self) -> String {
        if self.hyprland_omarchy {
            self.hyprland_source.clone()
        } else {
            format!("source = {}", self.hyprland_source)
        }
    }

    /// A gallery/sample model: defaults everywhere, one conflict-free
    /// recording target, built-in + agent commands, unmeasured perf.
    pub fn sample() -> Self {
        let bindings = keybindings::defaults();
        let config = Config {
            schema: None,
            version: 1,
            commands: vec![
                CommandDef {
                    id: "menu".into(),
                    say: vec!["open jisuno".into()],
                    steps: vec![jisuno_logic::voice_control::Step::JisunoMenu],
                    confirm: false,
                    when: None,
                    slots: Default::default(),
                    agent: false,
                },
                CommandDef {
                    id: "note".into(),
                    say: vec!["open note".into()],
                    steps: vec![jisuno_logic::voice_control::Step::JisunoSettings],
                    confirm: false,
                    when: None,
                    slots: Default::default(),
                    agent: true,
                },
            ],
            workspaces: Default::default(),
        };
        let (builtin_commands, agent_commands) = command_rows(&config);
        Self {
            pane: Pane::General,
            version: env!("CARGO_PKG_VERSION").into(),
            general: GeneralModel::default(),
            audio: AudioModel {
                input_device: "system".into(),
                devices: vec!["system".into(), "MacBook Air Microphone".into()],
                testing_mic: false,
            },
            model: ModelPaneModel {
                selected: ModelId::V3,
                downloaded: true,
                warm: false,
                loading: false,
                download: CardDownload::Idle,
                load_policy: "on_demand".into(),
                unload_after_idle_min: 10,
                cards: ModelPaneModel::cards_for(
                    ModelId::V3,
                    &ModelFacts::samples(),
                    |id| match id {
                        ModelId::V3 => CardStatus::Downloaded,
                        ModelId::V2 => CardStatus::NotDownloaded,
                        ModelId::NemotronStreamingInt8 => CardStatus::NotDownloaded,
                    },
                ),
                latency: None,
            },
            keybinding_rows: KeybindingRow::all_from(&bindings),
            recording: None,
            pending_conflict: None,
            keybinding_error: None,
            keybinding_warning: None,
            builtin_commands,
            agent_commands,
            workspaces: Vec::new(),
            appearance: AppearanceModel::default(),
            perf: performance_rows(&Default::default()),
            bench_running: false,
            files: file_rows("~/.config/jisuno", &[]),
            platform: Platform::MacOs,
            hyprland_conf_written: false,
            hyprland_source: HYPRLAND_PATH_SAMPLE.into(),
            hyprland_source_detail: "Add this line to hyprland.conf. Jisuno does not edit it."
                .into(),
            hyprland_omarchy: false,
            zoom: 1.0,
        }
    }

    /// The Linux sample: the same fixtures on the read-only Keybindings pane
    /// with the Hyprland config already written.
    pub fn sample_linux() -> Self {
        Self {
            platform: Platform::Linux,
            hyprland_conf_written: true,
            ..Self::sample()
        }
    }

    /// The Linux sample on Omarchy: the binds live in `shortcuts.lua`, so
    /// the row shows the bare path with the Omarchy caption.
    pub fn sample_linux_omarchy() -> Self {
        Self {
            platform: Platform::Linux,
            hyprland_conf_written: true,
            hyprland_source: "~/.config/jisuno/shortcuts.lua".into(),
            hyprland_source_detail:
                "Omarchy loads this file when jisuno is the default dictation backend.".into(),
            hyprland_omarchy: true,
            ..Self::sample()
        }
    }

    /// The sample with `selected` as the chosen model: its card is selected,
    /// the streaming latency card shows for cache-aware models, and the file
    /// status follows the sample (V3 downloaded, the rest not).
    pub fn sample_with_model(selected: ModelId) -> Self {
        let mut model = Self::sample();
        model.model.selected = selected;
        model.model.downloaded = true;
        model.model.cards = ModelPaneModel::cards_for(selected, &ModelFacts::samples(), |id| {
            if id == selected || id == ModelId::V3 {
                CardStatus::Downloaded
            } else {
                CardStatus::NotDownloaded
            }
        });
        model.model.latency = ModelPaneModel::latency_for(selected, LatencyModel::nemotron(160));
        model
    }
}

/// Typed intents the host must implement. The view never touches files or
/// the OS itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsIntent {
    /// Write one control: `key` is the file key (`hud`, `input_device`,
    /// `model`, `accent_dictate`, …), `file` names the file.
    SetSetting {
        file: &'static str,
        key: String,
        value: serde_json::Value,
    },
    /// Linux: write the bindings file (`jisuno.conf`, or `shortcuts.lua` on Omarchy).
    WriteHyprlandConfig,
    /// Copy text to the clipboard (Linux: the bindings line).
    CopyText(String),
    /// The key cell was clicked: enter recording mode for this command.
    StartRecording {
        command: Command,
        when: Option<When>,
    },
    /// Replace the conflicting binding (the other command goes `Not set`).
    ReplaceBinding,
    CancelRecording,
    /// `Set to default` for one command (conflicts handled as in Replace).
    ResetBinding(Command),
    OpenFile(&'static str),
    /// Open settings.json to edit the personal dictionary, adding an empty
    /// `dictionary` first when the file has none.
    EditDictionary,
    /// Copy the Files row error.
    CopyError(&'static str),
    DownloadModel(&'static str),
    /// Stop the running download of this model file.
    CancelDownload(&'static str),
    RemoveModel(&'static str),
    /// Make a downloaded model the selected one (`model` setting).
    SelectModel(ModelId),
    /// Streaming latency for a cache-aware model, in milliseconds.
    SetLatency(u32),
    WarmModel,
    UnloadModel,
    /// Run the mic level meter (nothing recorded).
    TestMic,
    /// Run `jisuno-bench` on the reference Mac.
    RunBench,
    SelectPane(Pane),
    /// Zoom the Settings window in, out, or back to 100 % (the sidebar
    /// stepper and Cmd/Ctrl with `+`, `-`, `0`).
    Zoom(ZoomChange),
}

/// One zoom step for [`SettingsIntent::Zoom`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoomChange {
    In,
    Out,
    Reset,
}

/// Apply a zoom step: 10 % steps between 70 % and 200 %; Reset is 100 %.
pub fn apply_zoom(zoom: f32, change: ZoomChange) -> f32 {
    use crate::tokens::{clamp_zoom, ZOOM_STEP};
    match change {
        ZoomChange::In => clamp_zoom(zoom + ZOOM_STEP),
        ZoomChange::Out => clamp_zoom(zoom - ZOOM_STEP),
        ZoomChange::Reset => 1.0,
    }
}

/// The zoom as a whole percentage for the sidebar stepper (`110%`).
pub fn zoom_label(zoom: f32) -> String {
    format!("{}%", (zoom * 100.0).round() as i32)
}

/// Which zoom step a key press asks for: Cmd (macOS) or Ctrl (Linux)
/// with `=`/`+`, `-`, or `0`. `None` for anything else.
pub fn zoom_change_for_key(key: &str, command_held: bool) -> Option<ZoomChange> {
    if !command_held {
        return None;
    }
    match key {
        "=" | "+" => Some(ZoomChange::In),
        "-" | "_" => Some(ZoomChange::Out),
        "0" => Some(ZoomChange::Reset),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_steps_stay_in_bounds() {
        assert!((apply_zoom(1.0, ZoomChange::In) - 1.1).abs() < 1e-4);
        assert!((apply_zoom(1.0, ZoomChange::Out) - 0.9).abs() < 1e-4);
        assert!((apply_zoom(1.7, ZoomChange::Reset) - 1.0).abs() < 1e-4);
        let mut zoom = 1.0;
        for _ in 0..30 {
            zoom = apply_zoom(zoom, ZoomChange::In);
        }
        assert!((zoom - 2.0).abs() < 1e-4);
        for _ in 0..30 {
            zoom = apply_zoom(zoom, ZoomChange::Out);
        }
        assert!((zoom - 0.7).abs() < 1e-4);
        assert_eq!(zoom_label(1.1), "110%");
        assert_eq!(zoom_label(0.7), "70%");
    }

    #[test]
    fn zoom_keys_need_the_command_modifier() {
        assert_eq!(zoom_change_for_key("=", true), Some(ZoomChange::In));
        assert_eq!(zoom_change_for_key("+", true), Some(ZoomChange::In));
        assert_eq!(zoom_change_for_key("-", true), Some(ZoomChange::Out));
        assert_eq!(zoom_change_for_key("0", true), Some(ZoomChange::Reset));
        assert_eq!(zoom_change_for_key("=", false), None);
        assert_eq!(zoom_change_for_key("a", true), None);
    }

    #[test]
    fn panes_come_in_sidebar_order() {
        let titles: Vec<&str> = Pane::all().iter().map(|p| p.title()).collect();
        assert_eq!(
            titles,
            [
                "General",
                "Audio",
                "Model",
                "Keybindings",
                "Commands",
                "Appearance",
                "Performance",
                "Files"
            ]
        );
    }

    /// `⌃⌥W` on macOS, `Ctrl+Alt+W` on Linux: the running platform's label.
    fn warm_label() -> &'static str {
        if cfg!(target_os = "macos") {
            "⌃⌥W"
        } else {
            "Ctrl+Alt+W"
        }
    }

    #[test]
    fn every_bindable_command_has_a_row() {
        let model = SettingsModel::sample();
        // 10 commands, voice.cancel twice (listening + confirming).
        assert_eq!(model.keybinding_rows.len(), 11);
        let unbound: Vec<_> = model
            .keybinding_rows
            .iter()
            .filter(|row| row.key.is_none())
            .map(|row| row.command.id())
            .collect();
        assert_eq!(unbound, ["model.unload", "jisuno.menu"]);
        let cancel: Vec<_> = model
            .keybinding_rows
            .iter()
            .filter(|row| row.command == Command::Cancel)
            .map(|row| row.when_display())
            .collect();
        assert_eq!(cancel, ["listening", "confirming"]);
    }

    #[test]
    fn recording_saves_a_simple_rebind() {
        let mut model = SettingsModel::sample();
        model.recording = Some(Recording {
            command: Command::Warm,
            when: None,
            live_display: "Press keys…".into(),
        });
        let key = Key::parse("ctrl+option+w").unwrap();
        // Re-saving the same key is not a conflict.
        let outcome = feed_recorded_key(&mut model, key);
        assert!(matches!(outcome, RecordOutcome::Saved { .. }));
        assert_eq!(model.recording, None);
    }

    #[test]
    fn recording_reports_conflicts_with_taken_by() {
        let mut model = SettingsModel::sample();
        // `ctrl+option+,` belongs to jisuno.settings: rebinding Warm to it
        // must report the conflict, not overwrite.
        model.recording = Some(Recording {
            command: Command::Warm,
            when: None,
            live_display: "Press keys…".into(),
        });
        let outcome = feed_recorded_key(&mut model, Key::parse("ctrl+option+,").unwrap());
        match outcome {
            RecordOutcome::Conflict { taken_by, when } => {
                assert_eq!(taken_by, Command::Settings);
                assert_eq!(when, None);
            }
            other => panic!("expected a conflict, got {other:?}"),
        }
        let pending = model.pending_conflict.as_ref().unwrap();
        assert_eq!(pending.taken_by_line(), "Taken by jisuno.settings (global)");
        // The old Warm binding stays until Replace.
        let warm = model
            .keybinding_rows
            .iter()
            .find(|row| row.command == Command::Warm)
            .unwrap();
        assert_eq!(warm.key_display(), warm_label());
    }

    #[test]
    fn recording_rejects_reserved_keys_inline() {
        let mut model = SettingsModel::sample();
        model.recording = Some(Recording {
            command: Command::Warm,
            when: None,
            live_display: "Press keys…".into(),
        });
        let outcome = feed_recorded_key(&mut model, Key::parse("cmd+space").unwrap());
        match outcome {
            RecordOutcome::Error(message) => {
                assert!(message.contains("Spotlight"), "{message}");
            }
            other => panic!("expected an error, got {other:?}"),
        }
        assert_eq!(model.recording, None);
        assert!(model.keybinding_error.is_some());
    }

    #[test]
    fn esc_cancels_and_keeps_the_old_binding() {
        let mut model = SettingsModel::sample();
        model.recording = Some(Recording {
            command: Command::Warm,
            when: None,
            live_display: "Press keys…".into(),
        });
        let outcome = feed_recorded_key(&mut model, Key::parse("escape").unwrap());
        assert!(matches!(outcome, RecordOutcome::Error(_)));
        let warm = model
            .keybinding_rows
            .iter()
            .find(|row| row.command == Command::Warm)
            .unwrap();
        assert_eq!(warm.key_display(), warm_label());
    }

    #[test]
    fn common_shortcuts_warn_but_save() {
        let warning = common_shortcut_warning(&Binding {
            key: Key::parse("cmd+w").unwrap(),
            hold: false,
            when: None,
            command: Command::Warm,
        });
        let warning = warning.expect("cmd+w must warn");
        assert!(warning.contains("Close"), "{warning}");
        assert!(warning.starts_with("Warning:"), "{warning}");
    }

    #[test]
    fn bluetooth_and_missing_device_notes() {
        let bt = AudioModel {
            input_device: "Bluetooth Headset".into(),
            devices: vec![],
            testing_mic: false,
        };
        assert!(bt.bluetooth_warning().unwrap().contains("compressed"));
        let wired = AudioModel {
            input_device: "system".into(),
            devices: vec![],
            testing_mic: false,
        };
        assert_eq!(wired.bluetooth_warning(), None);
        let missing = AudioModel {
            input_device: "Scarlett 2i2 (not connected)".into(),
            devices: vec![],
            testing_mic: false,
        };
        assert_eq!(
            missing.missing_device_note().as_deref(),
            Some("Mic \"Scarlett 2i2\" not found · using system input")
        );
        assert_eq!(wired.missing_device_note(), None);
    }

    #[test]
    fn model_state_lines() {
        let mut pane = SettingsModel::sample().model;
        assert_eq!(pane.state_line(), "Downloaded, not loaded");
        pane.warm = true;
        assert_eq!(pane.state_line(), "Downloaded, loaded (warm)");
        pane.downloaded = false;
        pane.warm = false;
        assert_eq!(pane.state_line(), "Not downloaded");
        pane.downloaded = false;
        pane.download = CardDownload::Running(42);
        assert_eq!(pane.state_line(), "Downloading 42%");
        pane.download = CardDownload::Cancelling;
        assert_eq!(pane.state_line(), "Cancelling…");
        assert_eq!(ModelId::V3.file_id(), "parakeet-tdt-0.6b-v3-int8");
        assert_eq!(ModelId::V2.label(), "Parakeet TDT 0.6B v2, int8");
    }

    /// A NotDownloaded card for `V2`.
    fn v2_card() -> ModelCard {
        ModelCard::new(
            &ModelFacts::sample(ModelId::V2),
            ModelId::V3,
            CardStatus::NotDownloaded,
        )
    }

    #[test]
    fn running_download_action_is_an_explicit_cancel() {
        let mut card = v2_card();
        assert_eq!(card.action().label(), "Download");
        assert!(card.action_enabled());
        assert_eq!(card.progress_line(), None);

        card.download = CardDownload::Running(42);
        assert_eq!(card.action(), CardAction::Cancel);
        assert_eq!(card.action().label(), "Cancel");
        assert!(card.action_enabled());
        assert_eq!(card.progress_line().as_deref(), Some("Downloading 42%"));

        card.download = CardDownload::Cancelling;
        assert_eq!(card.action().label(), "Cancelling…");
        assert!(!card.action_enabled());
        assert_eq!(card.progress_line().as_deref(), Some("Cancelling…"));
    }

    #[test]
    fn download_waits_while_another_model_downloads() {
        let mut card = v2_card();
        card.download = CardDownload::Other;
        assert_eq!(card.action(), CardAction::Download);
        assert!(!card.action_enabled());
        assert_eq!(card.progress_line(), None);
        // A downloaded card keeps its Use action while another model downloads.
        let mut used = ModelCard::new(
            &ModelFacts::sample(ModelId::V2),
            ModelId::V3,
            CardStatus::Downloaded,
        );
        used.download = CardDownload::Other;
        assert_eq!(used.action(), CardAction::Use);
        assert!(used.action_enabled());
    }

    #[test]
    fn failed_download_shows_its_reason_until_the_next_start() {
        let mut card = v2_card();
        assert_eq!(card.failure_line(), None);
        card.error = Some("No download source yet — use jisuno models import".into());
        assert_eq!(
            card.failure_line().as_deref(),
            Some("Download failed: No download source yet — use jisuno models import")
        );
        // Retry stays available, and the failure line is hidden while it runs.
        assert_eq!(card.action(), CardAction::Download);
        assert!(card.action_enabled());
        card.download = CardDownload::Running(0);
        assert_eq!(card.failure_line(), None);
        assert_eq!(card.action(), CardAction::Cancel);
        card.download = CardDownload::Cancelling;
        assert_eq!(card.failure_line(), None);
    }

    #[test]
    fn model_cards_cover_every_model_with_actions() {
        let model = SettingsModel::sample().model;
        assert_eq!(model.cards.len(), 3);
        assert_eq!(model.cards[2].id, ModelId::NemotronStreamingInt8);
        assert!(model.cards[0].selected);
        assert_eq!(model.cards[0].badges[0], "Default");
        assert_eq!(model.cards[0].action(), CardAction::Remove);
        assert_eq!(model.cards[1].action(), CardAction::Download);
        let use_v2 = ModelCard::new(
            &ModelFacts::sample(ModelId::V2),
            ModelId::V3,
            CardStatus::Downloaded,
        );
        assert_eq!(use_v2.action(), CardAction::Use);
        let loaded = ModelCard::new(
            &ModelFacts::sample(ModelId::V3),
            ModelId::V3,
            CardStatus::Loaded,
        );
        assert_eq!(loaded.action(), CardAction::Remove);
    }

    #[test]
    fn latency_card_only_for_cache_aware_models() {
        assert!(SettingsModel::sample().model.latency.is_none());
        let v3 = SettingsModel::sample_with_model(ModelId::V3);
        assert!(v3.model.latency.is_none());
        let nemotron = SettingsModel::sample_with_model(ModelId::NemotronStreamingInt8);
        let latency = nemotron.model.latency.expect("latency card");
        assert_eq!(
            latency.segment_labels(),
            ["80 ms", "160 ms", "560 ms", "1120 ms"]
        );
        assert_eq!(
            latency.caption(),
            "Lower latency shows words sooner; higher is more accurate. WER 8.4 / 7.7 / 7.1 / 6.9 % (NVIDIA model card)."
        );
        assert!(nemotron.model.cards[2].selected);
        assert_eq!(
            ModelId::NemotronStreamingInt8.file_id(),
            "nemotron-speech-streaming-en-0.6b-int8"
        );
    }

    #[test]
    fn card_facts_drive_size_and_licence_badges() {
        let model = SettingsModel::sample().model;
        // Parakeet v3 is about 671 MB; the streaming model is about 1.0 GB.
        assert_eq!(model.cards[0].size_label, "~671 MB");
        assert_eq!(model.cards[2].size_label, "~1.0 GB");
        assert_eq!(
            model.cards[2].badges,
            ["Streaming", "English", "NVIDIA OML"]
        );
        assert_eq!(
            model.cards[0].badges,
            ["Default", "25 languages", "CC-BY-4.0"]
        );
        assert!(model
            .cards
            .iter()
            .all(|card| !card.size_label.contains("TBD")));
        assert_eq!(size_text(661_331_448), "~661 MB");
    }

    #[test]
    fn model_ref_strings_split_into_id_and_latency() {
        assert_eq!(
            split_model_ref("nemotron-speech-streaming-en-0.6b-int8@560"),
            (Some(ModelId::NemotronStreamingInt8), Some(560))
        );
        assert_eq!(
            split_model_ref("parakeet-tdt-0.6b-v3-int8"),
            (Some(ModelId::V3), None)
        );
        assert_eq!(split_model_ref("nope@80"), (None, Some(80)));
        assert_eq!(
            short_model_label("nemotron-speech-streaming-en-0.6b-int8@560"),
            "Nemotron streaming · 560 ms"
        );
        assert_eq!(
            short_model_label("parakeet-tdt-0.6b-v3-int8"),
            "Parakeet v3"
        );
    }

    #[test]
    fn sidebar_line_shows_the_nemotron_latency() {
        let mut pane = SettingsModel::sample_with_model(ModelId::NemotronStreamingInt8).model;
        assert_eq!(
            pane.sidebar_line(),
            "Nemotron streaming · 160 ms · downloaded"
        );
        pane.warm = true;
        assert_eq!(pane.sidebar_line(), "Nemotron streaming · 160 ms · loaded");
    }

    #[test]
    fn sidebar_model_line_names_the_state() {
        let mut pane = SettingsModel::sample().model;
        assert_eq!(pane.sidebar_line(), "Parakeet v3 · downloaded");
        pane.warm = true;
        assert_eq!(pane.sidebar_line(), "Parakeet v3 · loaded");
        pane.warm = false;
        pane.downloaded = false;
        assert_eq!(pane.sidebar_line(), "Parakeet v3 · not downloaded");
    }

    #[test]
    fn general_model_defaults_show_confidence() {
        assert!(GeneralModel::default().hud_confidence);
        assert!(SettingsModel::sample().general.hud_confidence);
    }

    #[test]
    fn commands_split_builtin_and_agent() {
        let model = SettingsModel::sample();
        assert_eq!(model.builtin_commands.len(), 1);
        assert_eq!(model.agent_commands.len(), 1);
        assert!(!model.builtin_commands[0].agent);
        assert!(model.agent_commands[0].agent);
        assert!(model.builtin_commands[0].steps.contains("jisuno.menu"));
    }

    #[test]
    fn performance_table_has_twelve_ungated_rows() {
        let perf = performance_rows(&Default::default());
        assert_eq!(perf.len(), 12);
        assert_eq!(perf[0].target, "≤ 150 ms");
        assert_eq!(perf[7].target, "≤ 1.5 s");
        assert_eq!(perf[8].target, "< 1.2 GB");
        assert_eq!(perf[9].target, "< 60 MB");
        assert!(perf
            .iter()
            .all(|row| row.measured_display() == "not measured"));
        assert_eq!(perf_pass(&perf[0]), None);
    }

    #[test]
    fn omarchy_settings_row_shows_the_bare_path() {
        // Blocker regression: the `(loads automatically; …)` suffix used
        // to ride along into the clipboard. The Settings Copy target on
        // Omarchy is the bare `shortcuts.lua` path.
        let model = SettingsModel::sample_linux_omarchy();
        assert!(model.hyprland_omarchy);
        assert_eq!(model.hyprland_source, "~/.config/jisuno/shortcuts.lua");
        assert_eq!(
            model.hyprland_source_display(),
            "~/.config/jisuno/shortcuts.lua"
        );
        assert!(!model.hyprland_source_display().contains('('));
        assert_eq!(
            model.hyprland_source_detail,
            "Omarchy loads this file when jisuno is the default dictation backend."
        );
        let stock = SettingsModel::sample();
        assert!(!stock.hyprland_omarchy);
        assert_eq!(
            stock.hyprland_source_display(),
            "source = ~/.config/hypr/jisuno.conf"
        );
        assert_eq!(
            stock.hyprland_source_detail,
            "Add this line to hyprland.conf. Jisuno does not edit it."
        );
    }

    #[test]
    fn files_rows_flag_errors() {
        let rows = file_rows(
            "~/.config/jisuno",
            &[(
                "keybindings.json",
                "keybindings.json:12: unknown key \"hald\" · using last good config".into(),
            )],
        );
        assert_eq!(rows.len(), 4);
        assert_eq!(rows[0].status(), "OK");
        assert_eq!(rows[1].status(), "Error");
        assert!(rows[1].path.ends_with("/keybindings.json"));
        assert!(rows[1].error.as_ref().unwrap().contains("hald"));
    }

    #[test]
    fn accent_validation_matches_theme_rules() {
        assert_eq!(
            AppearanceModel::accent_error("accent_dictate", "#8b5cf6"),
            None
        );
        assert!(AppearanceModel::accent_error("accent_dictate", "red").is_some());
        assert!(AppearanceModel::accent_error("accent_dictate", "#8B5CF6").is_some());
    }
}
