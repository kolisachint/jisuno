//! Settings window view models (`app-ui.md` §5): one model per pane plus the
//! key-recording flow from `keybindings.md` §9.
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module. The
//! GPUI view (`settings_view`) renders [`SettingsModel`] and emits
//! [`SettingsIntent`]s; the app hosts it, writes files and feeds updated
//! models back. Key recording works the same way: the view enters recording
//! mode, the host feeds recorded [`Key`]s (from the event tap) to
//! [`feed_recorded_key`], and validation and conflict text come from
//! `jisuno-logic` keybinding APIs.

use jisuno_logic::keybindings::{self, Binding, Command, Key, Keybindings, When};

use crate::speech_model::{ModelFacts, ModelId};
use crate::status_model::{Fix, ModelPresence, Need, Status, System};

/// The seven Settings panes (§5), in sidebar order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pane {
    General,
    Audio,
    Model,
    Keys,
    Appearance,
    /// macOS permissions, or the connection to Omarchy.
    Access,
    Advanced,
}

impl Pane {
    pub const ALL: [Pane; 7] = [
        Pane::General,
        Pane::Audio,
        Pane::Model,
        Pane::Keys,
        Pane::Appearance,
        Pane::Access,
        Pane::Advanced,
    ];

    pub fn title(self, system: System) -> &'static str {
        match self {
            Pane::General => "General",
            Pane::Audio => "Audio",
            Pane::Model => "Model",
            Pane::Keys => "Keys",
            Pane::Appearance => "Appearance",
            Pane::Access => match system {
                System::MacOs => "Permissions",
                System::Omarchy => "Omarchy",
                System::Linux => "Hyprland",
            },
            Pane::Advanced => "Advanced",
        }
    }

    /// The words the search finds this pane by.
    fn keywords(self) -> &'static str {
        match self {
            Pane::General => "general overlay position hud notch mouse cursor live text partial confidence sure score red yellow insert paste type typing apps dictionary words clipboard restore session limit sounds start login",
            Pane::Audio => "audio input device microphone mic bluetooth airpods test level",
            Pane::Model => "model speech parakeet nemotron download remove use memory load unload idle delay latency streaming",
            Pane::Keys => "keys keybindings shortcut shortcuts hotkey dictate hold record cancel",
            Pane::Appearance => "appearance theme dark light system palette accent colour color time latency",
            Pane::Access => "permissions permission allow accessibility microphone omarchy hyprland connect wtype setup",
            Pane::Advanced => "advanced files settings.json keybindings.json theme.json config open speed benchmark measure targets memory",
        }
    }

    /// Every word of `query` starts a keyword of this pane. An empty query
    /// matches every pane.
    pub fn matches(self, query: &str) -> bool {
        query.to_lowercase().split_whitespace().all(|word| {
            self.keywords()
                .split(' ')
                .any(|keyword| keyword.starts_with(word))
        })
    }
}

/// General pane: `settings.json` keys (§5 table).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneralModel {
    pub hud: String,
    pub sounds: bool,
    pub partials: bool,
    /// `hud_confidence`: the score badge and the colours of unsure words.
    pub hud_confidence: bool,
    pub insert: String,
    pub insert_type_apps: Vec<String>,
    pub restore_clipboard: bool,
    pub dictation_limit_s: u32,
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
            login_item: false,
            dictionary_words: 0,
        }
    }
}

/// Audio pane: the device picker (§5).
#[derive(Debug, Clone, PartialEq)]
pub struct AudioModel {
    /// `settings.json` `input_device`; `system` is the system input.
    pub input_device: String,
    /// Connected devices, system input first.
    pub devices: Vec<String>,
    /// The level (0..=1) while the microphone test runs.
    pub test_level: Option<f32>,
}

impl AudioModel {
    pub fn bluetooth_warning(&self) -> Option<&'static str> {
        self.input_device
            .to_lowercase()
            .contains("bluetooth")
            .then_some("Bluetooth lowers the sound quality and adds delay. The built-in microphone works better for dictation.")
    }

    /// The saved device is not connected.
    pub fn missing_device_note(&self) -> Option<String> {
        (!self.devices.contains(&self.input_device)).then(|| {
            format!(
                "Mic \"{}\" not found · using system input",
                self.input_device
            )
        })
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
            CardStatus::Loaded => "In memory",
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

/// One selectable model card on the Model pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelCard {
    pub id: ModelId,
    /// Languages, licence and size.
    pub tags: Vec<String>,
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
        Self {
            id,
            tags: vec![
                id.languages().into(),
                facts.licence.clone(),
                facts.size_text(),
            ],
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

    /// The failure line of the last download: the reason.
    /// A user cancel records no error, so it shows nothing.
    pub fn failure_line(&self) -> Option<String> {
        match self.download {
            CardDownload::Idle | CardDownload::Other => self
                .error
                .as_ref()
                .map(|error| format!("The download failed: {error}")),
            CardDownload::Running(_) | CardDownload::Cancelling => None,
        }
    }
}

/// Chunk sizes the Nemotron model supports, in ms. The registry's
/// `latencies_ms` (`jisuno_asr::setup`) and `jisuno-logic`
/// `MODEL_LATENCIES_MS` must match.
pub const NEMOTRON_LATENCIES_MS: [u32; 4] = [80, 160, 560, 1120];

/// Model pane: the cards, the streaming delay, the load policy and what is in
/// memory (the presence itself is [`Status::model`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelPaneModel {
    pub load_policy: String,
    pub unload_after_idle_min: u32,
    /// One card per model, in registry order.
    pub cards: Vec<ModelCard>,
    /// The chosen streaming delay; only when the selected model streams.
    pub latency_ms: Option<u32>,
}

/// One row of the Keys pane: every command is listed; one without a binding
/// shows `Not set` (§5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeybindingRow {
    pub command: Command,
    pub key: Option<Key>,
    pub when: Option<When>,
}

impl KeybindingRow {
    /// What the command does, and when its key works.
    pub fn words(&self) -> (&'static str, &'static str) {
        match self.command {
            Command::Dictate => ("Dictate", "Hold, speak, let go"),
            Command::Cancel => ("Cancel", "While listening"),
            Command::Settings => ("Open Settings", "Anywhere"),
            Command::Warm => ("Load the model now", "Anywhere"),
            Command::Unload => ("Unload the model", "Anywhere"),
            Command::Menu => ("Open the Jisuno panel", "Anywhere"),
        }
    }

    pub fn key_display(&self) -> String {
        self.key
            .as_ref()
            .map(Key::display)
            .unwrap_or_else(|| "Not set".into())
    }

    /// The key is not the one Jisuno ships with.
    pub fn is_custom(&self) -> bool {
        let default = keybindings::defaults()
            .bindings
            .into_iter()
            .find(|binding| binding.command == self.command)
            .map(|binding| binding.key);
        self.key != default
    }

    /// One row per command, in the order people look for them; a command with
    /// two keys has two rows.
    pub fn all_from(bindings: &Keybindings) -> Vec<KeybindingRow> {
        [
            Command::Dictate,
            Command::Cancel,
            Command::Settings,
            Command::Warm,
            Command::Unload,
            Command::Menu,
        ]
        .into_iter()
        .flat_map(|command| {
            let mut rows: Vec<_> = bindings
                .bindings
                .iter()
                .filter(|b| b.command == command)
                .map(|b| KeybindingRow {
                    command,
                    key: Some(b.key.clone()),
                    when: b.when,
                })
                .collect();
            if rows.is_empty() {
                rows.push(KeybindingRow {
                    command,
                    key: None,
                    when: (command == Command::Cancel).then_some(When::Listening),
                });
            }
            rows
        })
        .collect()
    }
}

/// The in-progress key recording (`keybindings.md` §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recording {
    pub command: Command,
    /// The key as pressed so far (`Press keys…` until the first one).
    pub live_display: String,
    /// The key just pressed already belongs to another command: ask first.
    pub conflict: Option<(Key, Command)>,
}

impl Recording {
    pub fn new(command: Command) -> Self {
        Self {
            command,
            live_display: "Press keys…".into(),
            conflict: None,
        }
    }
}

/// What feeding a recorded key produced (§9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecordOutcome {
    /// Esc alone: the old binding stays.
    Cancelled,
    /// Saved, maybe with a warning on the row.
    Saved,
    /// Belongs to another command: the row asks before it moves the key.
    Conflict,
    /// Not allowed; the reason shows on the row.
    Rejected,
}

/// Appearance pane: `theme.json` keys (§5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppearanceModel {
    pub name: String,
    pub appearance: String,
    pub accent_dictate: String,
    pub show_latency: bool,
}

/// One speed target and what this computer measured (`jisuno.md` §6.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PerfRow {
    pub what: &'static str,
    pub target: &'static str,
    /// `None` shows `not measured`; never a simulated number.
    pub measured: Option<String>,
}

/// The speed targets, in the order `measured` gives their values.
pub fn performance_rows(measured: [Option<String>; 7]) -> Vec<PerfRow> {
    const ROWS: [(&str, &str); 7] = [
        ("Key up to text, model in memory, 5 s clip", "≤ 150 ms"),
        ("Last words after key up", "≤ 15 ms"),
        ("Final decode, 5 s clip", "≤ 100 ms"),
        ("Insert and restore clipboard", "≤ 10 ms"),
        ("Load the model", "≤ 1.5 s"),
        ("Memory with the model", "< 1.2 GB"),
        ("Memory without it", "< 60 MB"),
    ];
    ROWS.into_iter()
        .zip(measured)
        .map(|((what, target), measured)| PerfRow {
            what,
            target,
            measured,
        })
        .collect()
}

/// One settings file and its last error (§5, §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRow {
    pub name: &'static str,
    /// What it holds.
    pub title: &'static str,
    pub path: String,
    /// The §8 error copy (`<file>:<line>: <message> · using last good
    /// config`); `None` means `OK`.
    pub error: Option<String>,
}

/// The three settings files. An error starts with its file's name.
pub fn file_rows(config_dir: &str, errors: &[&str]) -> Vec<FileRow> {
    [
        ("settings.json", "All settings"),
        ("keybindings.json", "Keys"),
        ("theme.json", "Colours"),
    ]
    .into_iter()
    .map(|(name, title)| FileRow {
        name,
        title,
        path: format!("{config_dir}/{name}"),
        error: errors
            .iter()
            .find(|message| message.starts_with(name))
            .map(|message| message.to_string()),
    })
    .collect()
}

/// The Settings window model: the selected pane plus one sub-model per pane.
/// The host fills it from the settings files and writes back through intents.
#[derive(Debug, Clone, PartialEq)]
pub struct SettingsModel {
    pub status: Status,
    pub pane: Pane,
    /// The search field: its text, and whether it takes the keys.
    pub query: String,
    pub searching: bool,
    pub general: GeneralModel,
    pub audio: AudioModel,
    pub model: ModelPaneModel,
    pub keys: Vec<KeybindingRow>,
    pub recording: Option<Recording>,
    /// Why the last key was not saved, under its row.
    pub key_error: Option<(Command, String)>,
    /// Saved, but the key is a common shortcut in other apps.
    pub key_warning: Option<(Command, String)>,
    pub appearance: AppearanceModel,
    pub perf: Vec<PerfRow>,
    /// `jisuno-bench` is running, or why it did not.
    pub bench_running: bool,
    pub bench_error: Option<String>,
    pub files: Vec<FileRow>,
    /// Window zoom (1.0 = 100 %). The host scales the window's rem size by
    /// it, and every Settings length is in rems, so the whole view scales.
    pub zoom: f32,
}

impl SettingsModel {
    /// The bindings the rows describe.
    pub fn bindings(&self) -> Keybindings {
        Keybindings {
            bindings: self
                .keys
                .iter()
                .filter_map(|row| {
                    row.key
                        .clone()
                        .map(|key| binding(row.command, key, row.when))
                })
                .collect(),
        }
    }

    /// Give `key` to `command`; another command that had it goes `Not set`.
    pub fn set_key(&mut self, command: Command, key: Option<Key>) {
        let Some(index) = self.keys.iter().position(|row| row.command == command) else {
            return;
        };
        let when = self.keys[index].when;
        for row in &mut self.keys {
            if key.is_some() && row.key == key && row.when == when {
                row.key = None;
            }
        }
        self.keys[index].key = key;
        self.recording = None;
        self.key_error = None;
        self.key_warning = None;
    }

    /// Give `command` the key Jisuno ships with.
    pub fn reset_key(&mut self, command: Command) {
        let default = keybindings::defaults()
            .bindings
            .into_iter()
            .find(|binding| binding.command == command)
            .map(|binding| binding.key);
        self.set_key(command, default);
    }

    /// A sample on `system`: defaults everywhere, the default model in memory.
    pub fn sample(system: System) -> Self {
        let selected = ModelId::NemotronStreamingInt8;
        Self {
            status: Status::sample(system),
            pane: Pane::General,
            query: String::new(),
            searching: false,
            general: GeneralModel::default(),
            audio: AudioModel {
                input_device: "system".into(),
                devices: vec![
                    "system".into(),
                    "Built-in microphone".into(),
                    "AirPods Pro (Bluetooth)".into(),
                ],
                test_level: None,
            },
            model: ModelPaneModel {
                load_policy: "on_demand".into(),
                unload_after_idle_min: 10,
                cards: ModelFacts::samples()
                    .iter()
                    .map(|facts| {
                        let status = if facts.id == selected {
                            CardStatus::Loaded
                        } else {
                            CardStatus::NotDownloaded
                        };
                        ModelCard::new(facts, selected, status)
                    })
                    .collect(),
                latency_ms: Some(560),
            },
            keys: KeybindingRow::all_from(&keybindings::defaults()),
            recording: None,
            key_error: None,
            key_warning: None,
            appearance: AppearanceModel {
                name: "jisuno-dark".into(),
                appearance: "system".into(),
                accent_dictate: "#8b5cf6".into(),
                show_latency: false,
            },
            perf: performance_rows(Default::default()),
            bench_running: false,
            bench_error: None,
            files: file_rows("~/.config/jisuno", &[]),
            zoom: 1.0,
        }
    }

    /// The sample with everything that can go wrong on show.
    pub fn sample_with_problems(system: System) -> Self {
        let mut model = Self::sample(system);
        model.status.model = ModelPresence::Downloading { percent: 42 };
        model.status.needs = match system {
            System::MacOs => vec![Need::Accessibility],
            System::Omarchy | System::Linux => vec![Need::DictationKey {
                other: Some("Superwhisper".into()),
            }],
        };
        model.model.cards[0].status = CardStatus::NotDownloaded;
        model.model.cards[0].download = CardDownload::Running(42);
        model.model.cards[1].download = CardDownload::Other;
        model.model.cards[2].error = Some("no connection".into());
        model.audio.input_device = "AirPods Pro (Bluetooth)".into();
        model.audio.test_level = Some(0.6);
        model.recording = Some(Recording {
            command: Command::Warm,
            live_display: "⌃⌥,".into(),
            conflict: Key::parse("ctrl+option+,")
                .ok()
                .map(|key| (key, Command::Settings)),
        });
        model.files = file_rows(
            "~/.config/jisuno",
            &["keybindings.json:12: unknown key \"hald\" · using last good config"],
        );
        model
    }
}

fn binding(command: Command, key: Key, when: Option<When>) -> Binding {
    Binding {
        hold: matches!(key, Key::Hold(_)),
        key,
        when,
        command,
    }
}

/// Feed one recorded [`Key`] from the host's event tap into the recording.
/// Esc alone cancels, except for the Cancel command, whose key it can be.
pub fn feed_recorded_key(model: &mut SettingsModel, key: Key) -> RecordOutcome {
    let Some(recording) = model.recording.clone() else {
        return RecordOutcome::Cancelled;
    };
    let command = recording.command;
    let escape =
        matches!(&key, Key::Chord { modifiers, key } if modifiers.is_empty() && key == "escape");
    if escape && command != Command::Cancel {
        model.recording = None;
        return RecordOutcome::Cancelled;
    }
    let when = model
        .keys
        .iter()
        .find(|row| row.command == command)
        .and_then(|row| row.when);
    let wanted = binding(command, key.clone(), when);
    if let Some(error) = keybindings::validate_binding(&wanted)
        .into_iter()
        .find(|diagnostic| diagnostic.is_error())
    {
        model.recording = None;
        model.key_error = Some((command, error.message));
        return RecordOutcome::Rejected;
    }
    let taken = model
        .bindings()
        .conflict(&key, when)
        .map(|other| other.command)
        .filter(|other| *other != command);
    if let Some(other) = taken {
        model.recording = Some(Recording {
            command,
            live_display: key.display(),
            conflict: Some((key, other)),
        });
        return RecordOutcome::Conflict;
    }
    let warning = common_shortcut_warning(&wanted);
    model.set_key(command, Some(key));
    model.key_warning = warning.map(|warning| (command, warning));
    RecordOutcome::Saved
}

/// The common-shortcut warning (§8), from the parser that owns the list.
fn common_shortcut_warning(binding: &Binding) -> Option<String> {
    let doc = serde_json::json!({ "bindings": [binding_json(binding)] });
    let (_, warnings) = keybindings::parse_with_warnings(&doc.to_string()).ok()?;
    warnings.into_iter().map(|d| d.message).next()
}

/// One binding in the `keybindings.json` shape (`keybindings.md` §2).
pub fn binding_json(binding: &Binding) -> serde_json::Value {
    let mut row = serde_json::json!({
        "key": binding.key.to_file_string(),
        "command": binding.command.id(),
    });
    if binding.hold {
        row["hold"] = true.into();
    }
    if let Some(when) = binding.when {
        row["when"] = when.as_str().into();
    }
    row
}

/// Typed intents the host performs. The view never touches files or the
/// system itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingsIntent {
    /// Write one control: `key` is the file key (`hud`, `input_device`, …),
    /// `file` names the file.
    SetSetting {
        file: &'static str,
        key: String,
        value: serde_json::Value,
    },
    SelectPane(Pane),
    /// The search field was clicked: it takes the keys now.
    FocusSearch,
    /// The search text after a key press in the field.
    SetQuery(String),
    ClearSearch,
    /// The key cell was clicked: record a new key for this command.
    StartRecording(Command),
    /// Move the pressed key here from the command that has it.
    ReplaceBinding,
    CancelRecording,
    ResetBinding(Command),
    OpenFile(&'static str),
    /// Open settings.json with the place for this key in it.
    EditSetting(&'static str),
    DownloadModel(ModelId),
    CancelDownload(ModelId),
    RemoveModel(ModelId),
    SelectModel(ModelId),
    /// Show the microphone level for two seconds. Nothing is recorded.
    TestMicrophone,
    /// Streaming delay, in ms.
    SetLatency(u32),
    WarmModel,
    UnloadModel,
    RunBench,
    Fix(Fix),
    /// Give the dictation key back to the tool that had it.
    UndoConnect,
    OpenSetup,
    /// Zoom the window (the sidebar stepper, and Cmd/Ctrl with `+`, `-`, `0`).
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

/// Apply one key press to the search text: letters are added, Backspace takes
/// one away. `None` when the key is not for the search field.
pub fn search_after_key(query: &str, key: &str, typed: Option<&str>) -> Option<String> {
    if key == "backspace" {
        let mut shorter = query.to_string();
        shorter.pop();
        return Some(shorter);
    }
    let typed = typed.filter(|text| !text.is_empty() && !text.chars().any(char::is_control))?;
    Some(format!("{query}{typed}"))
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
    fn panes_are_named_for_the_system() {
        let titles = |system| Pane::ALL.map(|pane| pane.title(system));
        assert_eq!(
            titles(System::MacOs),
            [
                "General",
                "Audio",
                "Model",
                "Keys",
                "Appearance",
                "Permissions",
                "Advanced",
            ]
        );
        assert_eq!(titles(System::Omarchy)[5], "Omarchy");
    }

    #[test]
    fn search_finds_panes_by_the_words_on_them() {
        let found = |query: &str| {
            Pane::ALL
                .into_iter()
                .filter(|pane| pane.matches(query))
                .collect::<Vec<_>>()
        };
        assert_eq!(found(""), Pane::ALL);
        assert_eq!(found("bluetooth"), [Pane::Audio]);
        assert_eq!(found("Dark th"), [Pane::Appearance]);
        assert_eq!(found("micro"), [Pane::Audio, Pane::Access]);
        assert!(found("zebra").is_empty());
    }

    #[test]
    fn search_takes_letters_and_backspace_only() {
        assert_eq!(
            search_after_key("mi", "c", Some("c")).as_deref(),
            Some("mic")
        );
        assert_eq!(
            search_after_key("mic", "backspace", None).as_deref(),
            Some("mi")
        );
        assert_eq!(search_after_key("", "backspace", None).as_deref(), Some(""));
        assert_eq!(search_after_key("mic", "left", None), None);
        assert_eq!(search_after_key("mic", "enter", Some("\n")), None);
    }

    fn recording(command: Command) -> SettingsModel {
        SettingsModel {
            recording: Some(Recording::new(command)),
            ..SettingsModel::sample(System::MacOs)
        }
    }

    fn key_of(model: &SettingsModel, command: Command) -> Option<Key> {
        model
            .keys
            .iter()
            .find(|row| row.command == command)
            .and_then(|row| row.key.clone())
    }

    fn key(text: &str) -> Key {
        Key::parse(text).unwrap()
    }

    #[test]
    fn every_command_has_a_row() {
        let model = SettingsModel::sample(System::MacOs);
        assert_eq!(model.keys.len(), 6);
        let unset: Vec<_> = model
            .keys
            .iter()
            .filter(|row| row.key.is_none())
            .map(|row| row.command)
            .collect();
        assert_eq!(unset, [Command::Unload, Command::Menu]);
        assert!(model.keys.iter().all(|row| !row.is_custom()));
        assert_eq!(model.bindings(), {
            let mut rows = KeybindingRow::all_from(&keybindings::defaults());
            rows.retain(|row| row.key.is_some());
            Keybindings {
                bindings: rows
                    .into_iter()
                    .filter_map(|row| Some(binding(row.command, row.key?, row.when)))
                    .collect(),
            }
        });
    }

    #[test]
    fn recording_saves_a_new_key() {
        let mut model = recording(Command::Warm);
        assert_eq!(
            feed_recorded_key(&mut model, key("ctrl+option+l")),
            RecordOutcome::Saved
        );
        assert_eq!(model.recording, None);
        assert_eq!(key_of(&model, Command::Warm), Some(key("ctrl+option+l")));
        assert!(model.keys.iter().any(KeybindingRow::is_custom));
        model.reset_key(Command::Warm);
        assert!(!model.keys.iter().any(KeybindingRow::is_custom));
    }

    #[test]
    fn a_taken_key_asks_before_it_moves() {
        let mut model = recording(Command::Warm);
        let taken = key("ctrl+option+,");
        assert_eq!(
            feed_recorded_key(&mut model, taken.clone()),
            RecordOutcome::Conflict
        );
        // Nothing moves until the user says so.
        assert_eq!(key_of(&model, Command::Settings), Some(taken.clone()));
        let (pressed, owner) = model.recording.clone().unwrap().conflict.unwrap();
        assert_eq!((&pressed, owner), (&taken, Command::Settings));
        model.set_key(Command::Warm, Some(pressed));
        assert_eq!(key_of(&model, Command::Warm), Some(taken));
        assert_eq!(key_of(&model, Command::Settings), None);
        assert_eq!(model.recording, None);
    }

    #[test]
    fn a_reserved_key_is_refused_with_its_reason() {
        let mut model = recording(Command::Warm);
        assert_eq!(
            feed_recorded_key(&mut model, key("cmd+space")),
            RecordOutcome::Rejected
        );
        let (command, reason) = model.key_error.clone().unwrap();
        assert_eq!(command, Command::Warm);
        assert!(reason.contains("Spotlight"), "{reason}");
        assert_eq!(model.recording, None);
    }

    #[test]
    fn esc_keeps_the_old_key() {
        let mut model = recording(Command::Warm);
        let before = model.bindings();
        assert_eq!(
            feed_recorded_key(&mut model, key("escape")),
            RecordOutcome::Cancelled
        );
        assert_eq!(model.bindings(), before);
        assert_eq!(model.recording, None);
        // For the Cancel command itself, Esc is a key like any other.
        let mut model = recording(Command::Cancel);
        assert_eq!(
            feed_recorded_key(&mut model, key("escape")),
            RecordOutcome::Saved
        );
    }

    #[test]
    fn common_shortcuts_are_saved_with_a_warning() {
        let mut model = recording(Command::Warm);
        assert_eq!(
            feed_recorded_key(&mut model, key("cmd+w")),
            RecordOutcome::Saved
        );
        let (_, warning) = model.key_warning.clone().unwrap();
        assert!(warning.contains("Close"), "{warning}");
    }

    #[test]
    fn audio_notes() {
        let mut audio = SettingsModel::sample(System::MacOs).audio;
        assert_eq!(audio.bluetooth_warning(), None);
        assert_eq!(audio.missing_device_note(), None);
        audio.input_device = "AirPods Pro (Bluetooth)".into();
        assert!(audio.bluetooth_warning().is_some());
        audio.input_device = "Scarlett 2i2".into();
        assert_eq!(
            audio.missing_device_note().as_deref(),
            Some("Mic \"Scarlett 2i2\" not found · using system input")
        );
    }

    fn card(status: CardStatus) -> ModelCard {
        ModelCard::new(&ModelFacts::samples()[2], ModelId::V3, status)
    }

    #[test]
    fn card_actions_follow_the_file_and_the_download() {
        let mut card = card(CardStatus::NotDownloaded);
        assert_eq!(
            (card.action(), card.action_enabled()),
            (CardAction::Download, true)
        );
        card.download = CardDownload::Running(42);
        assert_eq!(
            (card.action(), card.action_enabled()),
            (CardAction::Cancel, true)
        );
        card.download = CardDownload::Cancelling;
        assert_eq!(
            (card.action(), card.action_enabled()),
            (CardAction::Cancelling, false)
        );
        // One download at a time.
        card.download = CardDownload::Other;
        assert_eq!(
            (card.action(), card.action_enabled()),
            (CardAction::Download, false)
        );
        card.status = CardStatus::Downloaded;
        assert_eq!(
            (card.action(), card.action_enabled()),
            (CardAction::Use, true)
        );
        card.selected = true;
        assert_eq!(card.action(), CardAction::Remove);
        assert_eq!(card.tags, ["English", "CC-BY-4.0", "661\u{a0}MB"]);
    }

    #[test]
    fn a_failed_download_shows_its_reason_until_the_next_one() {
        let mut card = card(CardStatus::NotDownloaded);
        assert_eq!(card.failure_line(), None);
        card.error = Some("no connection".into());
        assert_eq!(
            card.failure_line().as_deref(),
            Some("The download failed: no connection")
        );
        card.download = CardDownload::Running(0);
        assert_eq!(card.failure_line(), None);
    }

    #[test]
    fn file_rows_flag_the_file_with_the_error() {
        let rows = file_rows("~/.config/jisuno", &["keybindings.json:12: unknown key"]);
        let broken: Vec<_> = rows.iter().filter(|row| row.error.is_some()).collect();
        assert_eq!(broken.len(), 1);
        assert_eq!(broken[0].path, "~/.config/jisuno/keybindings.json");
    }
}
