//! The settings files: read at launch, read again when they change, and the
//! last good version kept when one has a mistake (`docs/design/app-ui.md` §8).

use std::path::Path;

use gpui::App;
use jisuno_logic::hold::{HoldMachine, Timing};
use jisuno_logic::keybindings::{self, Keybindings};
use jisuno_logic::settings::{self, ConfigDir, Settings};
use jisuno_ui::hud_model::{HudState, Problem};
use jisuno_ui::tokens::ThemeJson;

use super::model::{model_ref, ModelState};
use super::state::AppState;

pub(crate) const SETTINGS: &str = "settings.json";
pub(crate) const KEYBINDINGS: &str = "keybindings.json";
pub(crate) const THEME: &str = "theme.json";

/// Why a settings file gave no value.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LoadError {
    /// An editor may be in the middle of saving it: only logged.
    Unreadable(String),
    /// It has a mistake. The text is what people read.
    Mistake(String),
}

fn read(path: &Path) -> Result<String, LoadError> {
    std::fs::read_to_string(path)
        .map_err(|e| LoadError::Unreadable(format!("{} is not readable: {e}", path.display())))
}

fn mistake(message: impl std::fmt::Display) -> LoadError {
    LoadError::Mistake(format!("{message} · using last good config"))
}

pub(crate) fn load_settings(dir: &ConfigDir) -> Result<Settings, LoadError> {
    let text = read(&dir.settings_path())?;
    for key in settings::removed_keys(&text) {
        eprintln!("jisuno app: {SETTINGS}: `{key}` does nothing any more, skipped");
    }
    // The diagnostic names its file and line.
    Settings::parse(&text).map_err(mistake)
}

pub(crate) fn load_bindings(dir: &ConfigDir) -> Result<Keybindings, LoadError> {
    match keybindings::parse_with_warnings(&read(&dir.keybindings_path())?) {
        Ok((bindings, warnings)) => {
            for w in warnings {
                eprintln!("jisuno app: {KEYBINDINGS}:{}: {}", w.line, w.message);
            }
            Ok(bindings)
        }
        Err(errors) => Err(match errors.first() {
            Some(e) => mistake(format!("{KEYBINDINGS}:{}: {}", e.line, e.message)),
            None => mistake(format!("{KEYBINDINGS}: not valid")),
        }),
    }
}

pub(crate) fn load_theme(dir: &ConfigDir) -> Result<ThemeJson, LoadError> {
    ThemeJson::parse(&read(&dir.theme_path())?).map_err(|e| mistake(format!("{THEME}: {e:#}")))
}

/// The time rules of the hold machine for a dictation limit.
pub(crate) fn timing(limit_s: u32) -> Timing {
    Timing {
        dictation_limit_s: u64::from(limit_s),
        ..Timing::default()
    }
}

impl AppState {
    /// Read the files the watcher saw change.
    pub(crate) fn drain_watch(&mut self, cx: &mut App) {
        let changed: Vec<_> = self.watch_rx.try_iter().collect();
        if changed.is_empty() {
            return;
        }
        let Some(dir) = self.config_dir() else {
            return;
        };
        for path in changed {
            if path == dir.settings_path() {
                self.reload_settings(cx, &dir);
            } else if path == dir.keybindings_path() {
                self.reload_bindings(cx, &dir);
            } else if path == dir.theme_path() {
                self.reload_theme(cx, &dir);
            }
        }
    }

    pub(crate) fn config_dir(&self) -> Option<ConfigDir> {
        ConfigDir::resolve()
            .map_err(|e| self.log(&format!("no settings folder: {e:#}")))
            .ok()
    }

    /// Keep a value that loaded, or say what is wrong with its file.
    fn accept<T>(
        &mut self,
        cx: &mut App,
        file: &'static str,
        result: Result<T, LoadError>,
    ) -> Option<T> {
        match result {
            Ok(value) => {
                self.config_errors.remove(file);
                Some(value)
            }
            Err(LoadError::Unreadable(message)) => {
                self.log(&message);
                None
            }
            Err(LoadError::Mistake(message)) => {
                self.note_config_error(cx, file, message);
                None
            }
        }
    }

    pub(crate) fn reload_settings(&mut self, cx: &mut App, dir: &ConfigDir) {
        let Some(fresh) = self.accept(cx, SETTINGS, load_settings(dir)) else {
            return;
        };
        if fresh == self.settings {
            return;
        }
        self.log("settings reloaded");
        let old = std::mem::replace(&mut self.settings, fresh);
        if old.login_item != self.settings.login_item {
            self.apply_login_item(cx);
        }
        let model = model_ref(&self.settings);
        if model != self.model_name {
            self.model_name = model;
            self.model_present = self.model_usable();
            self.clear_fallback("model changed in settings");
            // Nothing in memory: the next dictation loads the new one.
            self.model_switch_due = matches!(
                self.model_state,
                ModelState::Warm | ModelState::Loading { .. }
            );
        }
    }

    pub(crate) fn reload_bindings(&mut self, cx: &mut App, dir: &ConfigDir) {
        let Some(fresh) = self.accept(cx, KEYBINDINGS, load_bindings(dir)) else {
            return;
        };
        if fresh == self.bindings {
            return;
        }
        self.log("keybindings reloaded");
        self.bindings = fresh;
        self.restart_tap();
        refresh_system_binds();
    }

    pub(crate) fn reload_theme(&mut self, cx: &mut App, dir: &ConfigDir) {
        if let Some(fresh) = self.accept(cx, THEME, load_theme(dir)) {
            if fresh != self.theme {
                self.theme = fresh;
                self.log("theme reloaded");
            }
        }
    }

    /// Show what is wrong with a settings file, once per mistake.
    pub(crate) fn note_config_error(&mut self, cx: &mut App, file: &'static str, message: String) {
        if self.config_errors.get(file) == Some(&message) {
            return;
        }
        self.log(&format!("config error: {message}"));
        self.config_errors.insert(file, message.clone());
        self.show_ephemeral(
            cx,
            HudState::Problem(Problem::Notice(message)),
            "config error",
        );
    }

    /// Register or unregister the login item. Runs outside an app bundle only
    /// log: macOS registers the signed app.
    pub(crate) fn apply_login_item(&mut self, cx: &mut App) {
        if !jisuno_platform::login_item::in_app_bundle() {
            self.log("login item: needs the bundled app");
            return;
        }
        if let Err(e) = jisuno_platform::login_item::set_enabled(self.settings.login_item) {
            self.log(&format!("login item: {e:#}"));
            self.show_ephemeral(
                cx,
                HudState::Problem(Problem::Notice(format!(
                    "Start at login did not change: {e}"
                ))),
                "login item failed",
            );
        }
    }

    /// Changes that must not touch a running dictation: the time limit and
    /// the model.
    pub(crate) fn apply_when_idle(&mut self, cx: &mut App) {
        if self.mic_open || self.pending.is_some() {
            return;
        }
        let limit_s = self.settings.dictation_limit_s;
        if limit_s != self.machine_limit_s {
            self.machine_limit_s = limit_s;
            let mut fresh = HoldMachine::new(timing(limit_s));
            fresh.set_model_warm(self.machine().is_model_warm());
            *self.machine() = fresh;
            self.log(&format!("dictation limit is {limit_s} s now"));
        }
        if std::mem::take(&mut self.model_switch_due) {
            self.switch_model(cx, "model changed");
        }
    }
}

/// Linux: the keys live in a file that Hyprland reads. Write it again, if
/// Jisuno wrote it before.
pub(crate) fn refresh_system_binds() {
    #[cfg(target_os = "linux")]
    std::thread::spawn(|| {
        if let Err(e) = crate::hyprland_setup::refresh() {
            eprintln!("jisuno app: Hyprland files not refreshed: {e:#}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mistake_names_its_file_and_line() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = ConfigDir::at(tmp.path());
        assert!(matches!(load_settings(&dir), Err(LoadError::Unreadable(_))));
        std::fs::write(dir.settings_path(), "{\n  \"hudd\": \"caret\"\n}\n").unwrap();
        std::fs::write(dir.keybindings_path(), "{\"bindings\": [\n{}\n]}").unwrap();
        std::fs::write(dir.theme_path(), "[]").unwrap();
        let text = |error: LoadError| match error {
            LoadError::Mistake(text) => text,
            LoadError::Unreadable(text) => panic!("unreadable: {text}"),
        };
        let settings = text(load_settings(&dir).unwrap_err());
        assert!(settings.starts_with("settings.json:"), "{settings}");
        assert!(settings.ends_with(" · using last good config"));
        let bindings = text(load_bindings(&dir).unwrap_err());
        assert!(bindings.starts_with("keybindings.json:"), "{bindings}");
        let theme = text(load_theme(&dir).unwrap_err());
        assert!(theme.starts_with("theme.json: "), "{theme}");
    }

    #[test]
    fn files_of_the_command_center_still_load() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = ConfigDir::at(tmp.path());
        std::fs::write(
            dir.settings_path(),
            r#"{"hands_free_silence_ms": 1500, "sounds": false}"#,
        )
        .unwrap();
        std::fs::write(
            dir.keybindings_path(),
            r#"{"bindings": [
                {"key": "right_option", "hold": true, "command": "voice.dictate"},
                {"key": "right_cmd", "hold": true, "command": "voice.command"},
                {"key": "ctrl+option+space", "command": "voice.hands_free_toggle"}
            ]}"#,
        )
        .unwrap();
        assert!(!load_settings(&dir).unwrap().sounds);
        assert_eq!(load_bindings(&dir).unwrap().bindings.len(), 1);
    }
}
