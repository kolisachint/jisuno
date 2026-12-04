//! Linux status surface: no tray, so the app publishes its state as
//! `status.json` under `$XDG_RUNTIME_DIR/jisuno/` and pokes waybar.
//!
//! The waybar custom module reads `jisuno ctl status --waybar` (the same
//! JSON as `status.json`: `{"text", "tooltip", "class"}`) and refreshes on
//! `SIGRTMIN+8`, which [`signal_waybar`] sends after every write. A failed
//! signal is ignored: waybar may simply not be running.
//!
//! The pure mapping ([`waybar_status`]) reuses the macOS icon vocabulary from
//! [`crate::status_item`] (state labels, badge suffixes), so both platforms
//! say the same things.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::hyprctl;
use crate::status_item::{accessibility_label, IconState};

/// Realtime signal waybar listens on for custom modules (`signal: 8`).
pub const WAYBAR_SIGNAL: &str = "-RTMIN+8";

/// Timeout for the `pkill` call; it returns at once.
const SIGNAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// Everything the status line shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusSnapshot {
    pub state: IconState,
    pub warning: bool,
    pub secure: bool,
    /// The model line, e.g. `Warm · ~0.9 GB · unloads in 10 min`.
    pub model_line: String,
    /// Permission rows: name and whether it is granted.
    pub permissions: Vec<(String, bool)>,
}

impl StatusSnapshot {
    /// The state before anything has been reported.
    pub fn initial() -> Self {
        Self {
            state: IconState::Idle { model_warm: false },
            warning: false,
            secure: false,
            model_line: "Not loaded · loads on first use".to_string(),
            permissions: Vec::new(),
        }
    }
}

/// The waybar payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaybarStatus {
    pub text: String,
    pub tooltip: String,
    pub class: String,
}

/// Short text and CSS class per state.
pub fn state_text_and_class(state: IconState) -> (&'static str, &'static str) {
    match state {
        IconState::Idle { .. } => ("idle", "idle"),
        IconState::ListeningDictate => ("dictating", "dictate"),
        IconState::ListeningCommand => ("command", "command"),
        IconState::Loading => ("loading", "loading"),
        IconState::Error => ("error", "error"),
    }
}

/// Pure: the waybar text, tooltip and class for `snapshot`.
pub fn waybar_status(snapshot: &StatusSnapshot) -> WaybarStatus {
    let (word, class) = state_text_and_class(snapshot.state);
    let mut text = word.to_string();
    let mut classes = vec![class.to_string()];
    if snapshot.warning {
        text.push_str(" !");
        classes.push("warning".to_string());
    }
    if snapshot.secure {
        text.push_str(" (secure input)");
        classes.push("secure".to_string());
    }

    let mut lines = vec![accessibility_label(
        snapshot.state,
        snapshot.warning,
        snapshot.secure,
    )];
    if !snapshot.model_line.is_empty() {
        lines.push(snapshot.model_line.clone());
    }
    for (name, granted) in &snapshot.permissions {
        let state = if *granted { "Allowed" } else { "Not allowed" };
        lines.push(format!("{name} — {state}"));
    }

    WaybarStatus {
        text,
        tooltip: lines.join("\n"),
        class: classes.join(" "),
    }
}

/// Pure: the JSON document (`status.json`, `ctl status --waybar`).
pub fn to_json(status: &WaybarStatus) -> Value {
    json!({
        "text": status.text,
        "tooltip": status.tooltip,
        "class": status.class,
    })
}

/// `$XDG_RUNTIME_DIR/jisuno/status.json`, or under the temp dir when the
/// runtime dir is unset (no session manager).
pub fn status_path() -> PathBuf {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("jisuno").join("status.json")
}

/// Write `status` to `path` atomically (temp file, then rename), so a reader
/// never sees a half-written document.
pub fn write_status(path: &Path, status: &WaybarStatus) -> Result<()> {
    let parent = path
        .parent()
        .context("status path has no parent directory")?;
    std::fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    let tmp = path.with_extension("json.tmp");
    let body = serde_json::to_string(&to_json(status)).context("serializing status")?;
    std::fs::write(&tmp, body).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// Send `SIGRTMIN+8` to waybar. Failure (no waybar, no pkill) is ignored.
pub fn signal_waybar() {
    let _ = hyprctl::run_quiet("pkill", &[WAYBAR_SIGNAL, "waybar"], None, SIGNAL_TIMEOUT);
}

/// Holds the snapshot and publishes it on every change.
pub struct Reporter {
    path: PathBuf,
    snapshot: std::sync::Mutex<StatusSnapshot>,
}

impl Reporter {
    /// A reporter writing to [`status_path`], with the initial state already
    /// published.
    pub fn new() -> Self {
        let reporter = Self {
            path: status_path(),
            snapshot: std::sync::Mutex::new(StatusSnapshot::initial()),
        };
        reporter.publish();
        reporter
    }

    /// Update the glyph state and badges.
    pub fn set_icon(&self, state: IconState, warning: bool, secure: bool) {
        self.update(|snapshot| {
            snapshot.state = state;
            snapshot.warning = warning;
            snapshot.secure = secure;
        });
    }

    /// Update the model line.
    pub fn set_model_line(&self, text: &str) {
        self.update(|snapshot| snapshot.model_line = text.to_string());
    }

    /// Add or update one permission row.
    pub fn set_permission(&self, name: &str, granted: bool) {
        self.update(
            |snapshot| match snapshot.permissions.iter_mut().find(|(n, _)| n == name) {
                Some(row) => row.1 = granted,
                None => snapshot.permissions.push((name.to_string(), granted)),
            },
        );
    }

    /// Apply `change`; publish only when something actually changed, so
    /// repeated identical updates do not signal waybar.
    fn update(&self, change: impl FnOnce(&mut StatusSnapshot)) {
        let changed = {
            let mut snapshot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            let before = snapshot.clone();
            change(&mut snapshot);
            *snapshot != before
        };
        if changed {
            self.publish();
        }
    }

    fn publish(&self) {
        let status = {
            let snapshot = self.snapshot.lock().unwrap_or_else(|e| e.into_inner());
            waybar_status(&snapshot)
        };
        if let Err(error) = write_status(&self.path, &status) {
            eprintln!("jisuno: status.json not written: {error:#}");
        }
        signal_waybar();
    }
}

impl Default for Reporter {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(state: IconState, warning: bool, secure: bool) -> StatusSnapshot {
        StatusSnapshot {
            state,
            warning,
            secure,
            model_line: "Warm · ~0.9 GB · unloads in 10 min".to_string(),
            permissions: vec![
                ("Microphone".to_string(), true),
                ("Text insertion".to_string(), false),
            ],
        }
    }

    #[test]
    fn idle_payload_has_text_tooltip_and_class() {
        let status = waybar_status(&snapshot(
            IconState::Idle { model_warm: true },
            false,
            false,
        ));
        assert_eq!(status.text, "idle");
        assert_eq!(status.class, "idle");
        assert_eq!(
            status.tooltip,
            "Jisuno, idle\nWarm · ~0.9 GB · unloads in 10 min\n\
             Microphone — Allowed\nText insertion — Not allowed"
        );
    }

    #[test]
    fn listening_states_map_to_their_classes() {
        let dictate = waybar_status(&snapshot(IconState::ListeningDictate, false, false));
        assert_eq!(
            (dictate.text.as_str(), dictate.class.as_str()),
            ("dictating", "dictate")
        );
        let command = waybar_status(&snapshot(IconState::ListeningCommand, false, false));
        assert_eq!(
            (command.text.as_str(), command.class.as_str()),
            ("command", "command")
        );
        assert_eq!(
            state_text_and_class(IconState::Loading),
            ("loading", "loading")
        );
        assert_eq!(state_text_and_class(IconState::Error), ("error", "error"));
    }

    #[test]
    fn badges_add_text_and_classes() {
        let status = waybar_status(&snapshot(IconState::Error, true, true));
        assert_eq!(status.text, "error ! (secure input)");
        assert_eq!(status.class, "error warning secure");
        assert!(status
            .tooltip
            .starts_with("Jisuno, needs attention, secure input on"));
    }

    #[test]
    fn json_has_the_three_waybar_keys() {
        let status = waybar_status(&snapshot(IconState::ListeningDictate, false, false));
        let value = to_json(&status);
        assert_eq!(value["text"], "dictating");
        assert_eq!(value["class"], "dictate");
        assert!(value["tooltip"].as_str().unwrap().contains("Microphone"));
        assert_eq!(value.as_object().unwrap().len(), 3);
    }

    #[test]
    fn status_path_lives_under_the_runtime_dir() {
        let path = status_path();
        assert!(path.ends_with("jisuno/status.json"));
    }

    #[test]
    fn write_status_replaces_the_file_atomically() {
        let dir = std::env::temp_dir().join(format!("jisuno-status-test-{}", std::process::id()));
        let path = dir.join("jisuno").join("status.json");
        let first = waybar_status(&StatusSnapshot::initial());
        write_status(&path, &first).unwrap();
        let second = waybar_status(&snapshot(IconState::ListeningCommand, false, false));
        write_status(&path, &second).unwrap();
        let read: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(read["text"], "command");
        assert!(!path.with_extension("json.tmp").exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn reporter_rows_update_in_place() {
        let reporter = Reporter {
            path: std::env::temp_dir().join(format!("jisuno-reporter-test-{}", std::process::id())),
            snapshot: std::sync::Mutex::new(StatusSnapshot::initial()),
        };
        reporter.set_permission("Hotkeys", false);
        reporter.set_permission("Hotkeys", true);
        reporter.set_icon(IconState::Loading, false, true);
        reporter.set_icon(IconState::Loading, false, true);
        let snapshot = reporter.snapshot.lock().unwrap().clone();
        assert_eq!(snapshot.permissions, vec![("Hotkeys".to_string(), true)]);
        assert!(snapshot.secure);
        assert_eq!(snapshot.state, IconState::Loading);
        std::fs::remove_file(&reporter.path).ok();
    }
}
