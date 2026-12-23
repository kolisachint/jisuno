//! The Settings window (`docs/design/app-ui.md` §5). Every control writes its
//! settings file and the app reads it back, so the files stay the one truth.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use gpui::{App, Div, KeyDownEvent};
use jisuno_audio::mic::Capture;
use jisuno_logic::keybindings::{Command, Key, Keybindings};
use jisuno_logic::settings::{self, write_atomic, Settings};
use jisuno_ui::hud_model::{HudState, Problem};
use jisuno_ui::settings_model::{
    apply_zoom, binding_json, feed_recorded_key, file_rows, search_after_key, zoom_change_for_key,
    AppearanceModel, AudioModel, CardStatus, GeneralModel, KeybindingRow, ModelCard,
    ModelPaneModel, Pane, RecordOutcome, Recording, SettingsIntent, SettingsModel,
};
use jisuno_ui::settings_view::settings_view;
use jisuno_ui::speech_model::ModelId;
use jisuno_ui::status_model::Fix;
use jisuno_ui::tokens::{
    Theme, SETTINGS_MIN_H, SETTINGS_MIN_W, SETTINGS_WINDOW_H, SETTINGS_WINDOW_W,
};

use super::config::{KEYBINDINGS, SETTINGS, THEME};
use super::model::{latency_of, model_id_part, model_ready, model_ref, ModelState};
use super::pipeline::{input_devices, open_input};
use super::screen::{open_file, window_options, Emit, Screen, ScreenWindow};
use super::state::AppState;
use super::status::model_facts;

const TITLE: &str = "Settings";

/// How long the microphone test listens.
const MIC_TEST_FOR: Duration = Duration::from_secs(2);

pub(crate) struct SettingsHandle {
    window: ScreenWindow<SettingsModel>,
    /// The model last drawn. It carries what only the window knows: the pane,
    /// the search, and a key being recorded.
    last: SettingsModel,
}

/// The microphone test of the Audio pane. Nothing is kept or written.
pub(crate) struct MicTest {
    capture: Capture,
    until: Instant,
    level: f32,
}

impl Screen for SettingsModel {
    type Intent = SettingsIntent;

    fn draw(&self, theme: &Theme, emit: Emit<SettingsIntent>) -> Div {
        settings_view(self, theme, emit)
    }

    fn zoom(&self) -> f32 {
        self.zoom
    }

    fn on_key(&self, event: &KeyDownEvent) -> Option<SettingsIntent> {
        if self.recording.is_some() {
            // The key tap delivers the key.
            return None;
        }
        let stroke = &event.keystroke;
        let command = if cfg!(target_os = "macos") {
            stroke.modifiers.platform
        } else {
            stroke.modifiers.control
        };
        if let Some(change) = zoom_change_for_key(&stroke.key, command) {
            return Some(SettingsIntent::Zoom(change));
        }
        if !self.searching || command {
            return None;
        }
        if stroke.key == "escape" {
            return Some(SettingsIntent::ClearSearch);
        }
        search_after_key(&self.query, &stroke.key, stroke.key_char.as_deref())
            .map(SettingsIntent::SetQuery)
    }
}

impl AppState {
    pub(crate) fn open_settings(&mut self, cx: &mut App) {
        if let Some(settings) = &self.settings_win {
            self.raise(cx, &settings.window, TITLE);
            return;
        }
        self.access.check_soon();
        let model = self.settings_model(None);
        let opened = ScreenWindow::open(
            cx,
            gpui::WindowOptions {
                window_min_size: Some(gpui::size(
                    gpui::px(SETTINGS_MIN_W),
                    gpui::px(SETTINGS_MIN_H),
                )),
                ..window_options(cx, TITLE, SETTINGS_WINDOW_W, SETTINGS_WINDOW_H)
            },
            model.clone(),
            self.ui_theme(cx),
            self.settings_tx.clone(),
        );
        match opened {
            Ok(window) => {
                #[cfg(target_os = "macos")]
                cx.activate(true);
                self.log("settings open");
                self.settings_win = Some(SettingsHandle {
                    window,
                    last: model,
                });
            }
            Err(e) => self.log(&format!("settings did not open: {e:#}")),
        }
    }

    fn settings_model(&self, last: Option<&SettingsModel>) -> SettingsModel {
        let errors: Vec<&str> = self.config_errors.values().map(String::as_str).collect();
        let folder = self
            .config_dir()
            .map(|dir| shorten_home(dir.root()))
            .unwrap_or_default();
        SettingsModel {
            status: self.ui_status(),
            pane: last.map_or(Pane::General, |last| last.pane),
            query: last.map(|last| last.query.clone()).unwrap_or_default(),
            searching: last.is_some_and(|last| last.searching),
            general: general_model(&self.settings),
            audio: AudioModel {
                input_device: self.settings.input_device.clone(),
                devices: std::iter::once("system".to_string())
                    .chain(input_devices())
                    .collect(),
                test_level: self.mic_test.as_ref().map(|test| test.level),
            },
            model: self.model_pane(),
            keys: KeybindingRow::all_from(&self.bindings),
            recording: last.and_then(|last| last.recording.clone()),
            key_error: last.and_then(|last| last.key_error.clone()),
            key_warning: last.and_then(|last| last.key_warning.clone()),
            appearance: AppearanceModel {
                name: self.theme.name.clone(),
                appearance: self.theme.appearance.clone(),
                accent_dictate: self.theme.accent_dictate.clone(),
                show_latency: self.theme.show_latency,
            },
            perf: self.bench.rows(),
            bench_running: self.bench.running,
            bench_error: self.bench.error.clone(),
            files: file_rows(&folder, &errors),
            zoom: self.settings_zoom,
        }
    }

    fn model_pane(&self) -> ModelPaneModel {
        let selected =
            ModelId::from_file_id(model_id_part(&self.model_name)).unwrap_or(ModelId::ALL[0]);
        let in_memory = (self.model_state == ModelState::Warm)
            .then(|| model_id_part(self.active_model()).to_string());
        let cards = model_facts()
            .iter()
            .map(|facts| {
                let id = facts.id.file_id();
                let status = if in_memory.as_deref() == Some(id) {
                    CardStatus::Loaded
                } else if model_ready(id) {
                    CardStatus::Downloaded
                } else {
                    CardStatus::NotDownloaded
                };
                let mut card = ModelCard::new(facts, selected, status);
                (card.download, card.error) = self.card_download(id);
                card.notice = self.remove_notices.get(id).cloned();
                card
            })
            .collect();
        ModelPaneModel {
            load_policy: match self.settings.model_load {
                settings::ModelLoad::OnDemand => "on_demand",
                settings::ModelLoad::AtLogin => "at_login",
            }
            .into(),
            unload_after_idle_min: self.settings.unload_after_idle_min,
            cards,
            latency_ms: latency_of(&model_ref(&self.settings)),
        }
    }

    pub(crate) fn drain_settings(&mut self, cx: &mut App) {
        let intents: Vec<SettingsIntent> = self.settings_rx.try_iter().collect();
        for intent in intents {
            self.log(&format!("settings: {}", intent_name(&intent)));
            self.on_settings_intent(cx, intent);
        }
    }

    fn on_settings_intent(&mut self, cx: &mut App, intent: SettingsIntent) {
        match intent {
            SettingsIntent::SetSetting { file, key, value } => {
                let file = if file == "theme" { THEME } else { SETTINGS };
                self.write_setting(cx, file, &key, value);
            }
            SettingsIntent::SelectPane(pane) => self.edit_settings(|model| {
                model.pane = pane;
                model.searching = !model.query.is_empty();
            }),
            SettingsIntent::FocusSearch => self.edit_settings(|model| model.searching = true),
            SettingsIntent::SetQuery(query) => self.edit_settings(|model| {
                // Follow the search to the first pane that matches.
                if !model.pane.matches(&query) {
                    if let Some(pane) = Pane::ALL.into_iter().find(|pane| pane.matches(&query)) {
                        model.pane = pane;
                    }
                }
                model.query = query;
            }),
            SettingsIntent::ClearSearch => self.edit_settings(|model| {
                model.query.clear();
                model.searching = false;
            }),
            SettingsIntent::StartRecording(command) => self.start_recording(cx, command),
            SettingsIntent::CancelRecording => {
                self.end_recording();
                self.edit_settings(|model| model.recording = None);
            }
            SettingsIntent::ReplaceBinding => {
                self.end_recording();
                self.edit_settings(|model| {
                    let conflict = model
                        .recording
                        .take()
                        .and_then(|r| r.conflict.map(|(key, _)| (r.command, key)));
                    if let Some((command, key)) = conflict {
                        model.set_key(command, Some(key));
                    }
                });
                self.write_bindings(cx);
            }
            SettingsIntent::ResetBinding(command) => {
                self.edit_settings(|model| model.reset_key(command));
                self.write_bindings(cx);
            }
            SettingsIntent::OpenFile(name) => self.open_config_file(name),
            SettingsIntent::EditSetting(key) => self.edit_setting_by_hand(cx, key),
            SettingsIntent::DownloadModel(id) => self.start_download(id.file_id().to_string()),
            SettingsIntent::CancelDownload(id) => self.cancel_download(id.file_id(), "settings"),
            SettingsIntent::RemoveModel(id) => self.remove_model(id.file_id()),
            SettingsIntent::SelectModel(id) => {
                self.write_setting(cx, SETTINGS, "model", id.file_id().into());
            }
            SettingsIntent::TestMicrophone => self.start_mic_test(cx),
            SettingsIntent::SetLatency(ms) => {
                self.write_setting(cx, SETTINGS, "model_latency_ms", ms.into());
            }
            SettingsIntent::WarmModel => self.start_load(cx, "settings"),
            SettingsIntent::UnloadModel => self.unload_model("settings"),
            SettingsIntent::RunBench => {
                let model = model_id_part(&self.model_name).to_string();
                self.bench.run(model);
            }
            SettingsIntent::Fix(fix) => self.perform_fix(cx, fix),
            SettingsIntent::UndoConnect => self.undo_connect(),
            SettingsIntent::OpenSetup => self.open_setup(cx),
            SettingsIntent::Zoom(change) => {
                self.settings_zoom = apply_zoom(self.settings_zoom, change);
            }
        }
    }

    /// Change what only the window knows; the next redraw shows it.
    fn edit_settings(&mut self, edit: impl FnOnce(&mut SettingsModel)) {
        if let Some(settings) = &mut self.settings_win {
            edit(&mut settings.last);
        }
    }

    pub(crate) fn refresh_settings(&mut self, cx: &mut App) {
        let Some(settings) = &self.settings_win else {
            return;
        };
        let model = self.settings_model(Some(&settings.last));
        if settings.window.show(cx, model.clone(), self.ui_theme(cx)) {
            self.edit_settings(|last| *last = model);
        } else {
            self.settings_win = None;
            self.mic_test = None;
            self.end_recording();
            self.log("settings closed");
        }
    }

    // --- Key recording ---

    fn start_recording(&mut self, cx: &mut App, command: Command) {
        if self.tap.is_none() {
            // The keys come from the tap, and that needs Accessibility.
            self.perform_fix(cx, Fix::Accessibility);
            return;
        }
        self.edit_settings(|model| {
            model.recording = Some(Recording::new(command));
            model.key_error = None;
            model.key_warning = None;
        });
        self.tap_capture.store(true, Ordering::SeqCst);
        self.restart_tap();
    }

    /// Keys go to the other apps again.
    fn end_recording(&mut self) {
        if self.tap_capture.swap(false, Ordering::SeqCst) {
            self.restart_tap();
        }
    }

    /// The key pressed while a recording waits.
    pub(crate) fn record_key(&mut self, cx: &mut App, key: Key) {
        let Some(settings) = &mut self.settings_win else {
            self.end_recording();
            return;
        };
        let outcome = feed_recorded_key(&mut settings.last, key);
        self.log(&format!("key recording: {outcome:?}"));
        if outcome != RecordOutcome::Conflict {
            self.end_recording();
        }
        if outcome == RecordOutcome::Saved {
            self.write_bindings(cx);
        }
    }

    /// Write the Keys pane's rows to `keybindings.json` and use them.
    fn write_bindings(&mut self, cx: &mut App) {
        let (Some(settings), Some(dir)) = (&self.settings_win, self.config_dir()) else {
            return;
        };
        let text = bindings_text(&settings.last.bindings());
        match write_atomic(&dir.keybindings_path(), &text) {
            Ok(()) => self.reload_bindings(cx, &dir),
            Err(e) => self.note_config_error(cx, KEYBINDINGS, format!("{KEYBINDINGS}: {e:#}")),
        }
    }

    // --- Settings files ---

    /// Write one setting to its file and use it. `key` may have dots
    /// (`hud.show_latency`).
    pub(crate) fn write_setting(
        &mut self,
        cx: &mut App,
        file: &'static str,
        key: &str,
        value: serde_json::Value,
    ) {
        let Some(dir) = self.config_dir() else {
            return;
        };
        let path = if file == THEME {
            dir.theme_path()
        } else {
            dir.settings_path()
        };
        let written = std::fs::read_to_string(&path)
            .map_err(anyhow::Error::from)
            .and_then(|text| with_setting(&text, key, value))
            .and_then(|text| write_atomic(&path, &text));
        if let Err(e) = written {
            self.note_config_error(cx, file, format!("{file}: {key} not changed: {e:#}"));
        } else if file == THEME {
            self.reload_theme(cx, &dir);
        } else {
            self.reload_settings(cx, &dir);
        }
    }

    /// Open settings.json with the place for `key` in it: an older file may
    /// not have the key yet.
    fn edit_setting_by_hand(&mut self, cx: &mut App, key: &'static str) {
        let defaults: serde_json::Value =
            serde_json::to_value(Settings::default()).unwrap_or_default();
        let has_key = self
            .config_dir()
            .and_then(|dir| std::fs::read_to_string(dir.settings_path()).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|doc| doc.get(key).is_some());
        if !has_key {
            self.write_setting(cx, SETTINGS, key, defaults[key].clone());
        }
        self.open_config_file(SETTINGS);
    }

    fn open_config_file(&self, name: &str) {
        let Some(dir) = self.config_dir() else {
            return;
        };
        let path = match name {
            KEYBINDINGS => dir.keybindings_path(),
            THEME => dir.theme_path(),
            _ => dir.settings_path(),
        };
        if let Err(e) = open_file(&path) {
            self.log(&format!("{name} did not open: {e}"));
        }
    }

    // --- Models and microphone ---

    fn remove_model(&mut self, file_id: &str) {
        let running = self
            .download
            .as_ref()
            .filter(|active| active.model_id == file_id);
        let notice = match running {
            Some(active) if active.cancelled() => {
                Some("The download is still stopping. Try again in a moment.".to_string())
            }
            Some(_) => Some("Cancel the download first.".to_string()),
            None => jisuno_asr::setup::Model::parse(file_id)
                .and_then(|model| jisuno_asr::setup::remove(&model))
                .err()
                .map(|e| format!("Not removed: {e}")),
        };
        self.log(&format!(
            "remove {file_id}: {}",
            notice.as_deref().unwrap_or("done")
        ));
        match notice {
            Some(notice) => {
                self.remove_notices.insert(file_id.to_string(), notice);
            }
            None => {
                self.remove_notices.remove(file_id);
            }
        }
        self.model_present = self.model_usable();
    }

    fn start_mic_test(&mut self, cx: &mut App) {
        if self.mic_open {
            return;
        }
        if let Some(fix) = self.access.microphone().map(|need| need.fix()) {
            self.perform_fix(cx, fix);
            return;
        }
        match open_input(&self.settings.input_device) {
            Ok(capture) => {
                self.mic_test = Some(MicTest {
                    capture,
                    until: Instant::now() + MIC_TEST_FOR,
                    level: 0.0,
                });
            }
            Err(e) => {
                self.log(&format!("microphone test: {e:#}"));
                let problem = Problem::NoMicrophone;
                self.show_ephemeral(cx, HudState::Problem(problem), "microphone test failed");
            }
        }
    }

    pub(crate) fn poll_mic_test(&mut self) {
        let Some(test) = &mut self.mic_test else {
            return;
        };
        if Instant::now() >= test.until {
            self.mic_test = None;
            return;
        }
        // Speech is about 0.05 RMS; the bar is full at 0.125.
        for chunk in test.capture.chunks.try_iter() {
            let level = (jisuno_logic::vad::rms(&chunk) * 8.0).min(1.0);
            test.level = level.max(test.level * 0.9);
        }
    }
}

/// The log keeps what was changed, never what was typed into the search.
fn intent_name(intent: &SettingsIntent) -> String {
    match intent {
        SettingsIntent::SetQuery(_) => "search".to_string(),
        other => format!("{other:?}"),
    }
}

fn general_model(s: &Settings) -> GeneralModel {
    GeneralModel {
        hud: match s.hud {
            settings::Hud::Caret => "caret",
            settings::Hud::Notch => "notch",
            settings::Hud::Cursor => "cursor",
            settings::Hud::Off => "off",
        }
        .into(),
        sounds: s.sounds,
        partials: s.partials,
        hud_confidence: s.hud_confidence,
        insert: match s.insert {
            settings::Insert::Paste => "paste",
            settings::Insert::Type => "type",
        }
        .into(),
        insert_type_apps: s.insert_type_apps.clone(),
        restore_clipboard: s.restore_clipboard,
        dictation_limit_s: s.dictation_limit_s,
        login_item: s.login_item,
        dictionary_words: s.dictionary.len(),
    }
}

/// `path` with `~` for the home folder.
fn shorten_home(path: &std::path::Path) -> String {
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    jisuno_logic::hyprland::tilde_path(path, home.as_deref())
        .display()
        .to_string()
}

/// `keybindings.json` for `bindings`.
fn bindings_text(bindings: &Keybindings) -> String {
    let doc = serde_json::json!({
        "$schema": "./schemas/keybindings.schema.json",
        "bindings": bindings.bindings.iter().map(binding_json).collect::<Vec<_>>(),
    });
    format!("{doc:#}\n")
}

/// The settings file `text` with `key` set to `value`. Folders of a dotted key
/// that are missing (or null) are made; anything else in their place is an
/// error.
fn with_setting(text: &str, key: &str, value: serde_json::Value) -> anyhow::Result<String> {
    let mut doc: serde_json::Value = serde_json::from_str(text)?;
    let mut node = &mut doc;
    for part in key.split('.') {
        if node.is_null() {
            *node = serde_json::json!({});
        }
        node = node
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("`{part}` is not inside a JSON object"))?
            .entry(part)
            .or_insert(serde_json::Value::Null);
    }
    *node = value;
    Ok(format!("{doc:#}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use jisuno_logic::keybindings;
    use serde_json::json;

    fn set(doc: serde_json::Value, key: &str, value: serde_json::Value) -> serde_json::Value {
        serde_json::from_str(&with_setting(&doc.to_string(), key, value).unwrap()).unwrap()
    }

    #[test]
    fn a_setting_changes_and_the_rest_stays() {
        assert_eq!(
            set(json!({"a": 1, "b": [2]}), "a", json!(3)),
            json!({"a": 3, "b": [2]})
        );
        for doc in [json!({}), json!({"hud": null}), json!({"hud": {}})] {
            assert_eq!(
                set(doc, "hud.show_latency", json!(true)),
                json!({"hud": {"show_latency": true}})
            );
        }
    }

    #[test]
    fn a_setting_never_replaces_something_else() {
        assert!(with_setting("[1]", "a", json!(1)).is_err());
        assert!(with_setting(r#"{"hud": 5}"#, "hud.show_latency", json!(true)).is_err());
        assert!(with_setting("{ broken", "a", json!(1)).is_err());
    }

    #[test]
    fn bindings_survive_the_round_trip() {
        let bindings = keybindings::defaults();
        assert_eq!(
            keybindings::parse(&bindings_text(&bindings)).unwrap(),
            bindings
        );
    }

    #[test]
    fn the_delay_options_match_the_registry() {
        let streaming = jisuno_asr::setup::Model::NemotronStreamingEnInt8
            .info()
            .streaming;
        let jisuno_asr::transcribe::Streaming::CacheAware { latencies_ms, .. } = streaming else {
            panic!("Nemotron streams");
        };
        assert_eq!(
            latencies_ms,
            jisuno_ui::settings_model::NEMOTRON_LATENCIES_MS
        );
        assert_eq!(latencies_ms, jisuno_logic::settings::MODEL_LATENCIES_MS);
    }
}
