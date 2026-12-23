//! What Jisuno remembers between launches, so it asks for nothing twice:
//! `state.json` in `~/Library/Application Support/jisuno/` (macOS) or
//! `~/.local/state/jisuno/` (Linux). Not a settings file: the user never edits
//! it, and it holds no dictated text.

use std::path::{Path, PathBuf};

use jisuno_logic::settings::write_atomic;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedState {
    /// The version that ran last. macOS can treat a new one as a new app.
    pub version: Option<String>,
    /// macOS: every permission was there when Jisuno last looked.
    pub had_access: bool,
    /// Linux: Omarchy's dictation tool (empty without Omarchy) the last time a
    /// key press reached Jisuno. The key works while that has not changed.
    pub key_worked_with: Option<String>,
    /// Omarchy: the dictation tool to give the key back to.
    pub previous_tool: Option<String>,
}

impl SavedState {
    /// The saved state, or the default when there is none to read.
    pub fn load() -> Self {
        path()
            .map(|path| Self::load_from(&path))
            .unwrap_or_default()
    }

    /// Change the saved state on disk and return it. The file is read again
    /// first: `jisuno setup hyprland` may have changed it.
    pub fn update(change: impl FnOnce(&mut Self)) -> Self {
        match path() {
            Some(path) => Self::update_at(&path, change),
            None => {
                let mut state = Self::default();
                change(&mut state);
                state
            }
        }
    }

    fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn update_at(path: &Path, change: impl FnOnce(&mut Self)) -> Self {
        let old = Self::load_from(path);
        let mut state = old.clone();
        change(&mut state);
        if state != old {
            let written = serde_json::to_string_pretty(&state)
                .map_err(anyhow::Error::from)
                .and_then(|text| write_atomic(path, &format!("{text}\n")));
            if let Err(e) = written {
                eprintln!("jisuno: state.json not written: {e:#}");
            }
        }
        state
    }
}

fn path() -> Option<PathBuf> {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty())?;
    Some(path_in(Path::new(&home), cfg!(target_os = "macos")))
}

fn path_in(home: &Path, macos: bool) -> PathBuf {
    home.join(if macos {
        "Library/Application Support/jisuno/state.json"
    } else {
        ".local/state/jisuno/state.json"
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_change_survives_and_keeps_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = path_in(dir.path(), false);
        assert_eq!(SavedState::load_from(&path), SavedState::default());
        SavedState::update_at(&path, |state| state.version = Some("0.3.4".into()));
        let state = SavedState::update_at(&path, |state| state.had_access = true);
        assert_eq!(state, SavedState::load_from(&path));
        assert_eq!(state.version.as_deref(), Some("0.3.4"));
        assert!(state.had_access);
    }

    #[test]
    fn a_broken_or_newer_file_reads_as_far_as_it_can() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        std::fs::write(&path, "{ not json").unwrap();
        assert_eq!(SavedState::load_from(&path), SavedState::default());
        std::fs::write(&path, r#"{"had_access": true, "later": 1}"#).unwrap();
        assert!(SavedState::load_from(&path).had_access);
    }
}
