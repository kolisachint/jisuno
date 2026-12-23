//! Linux status surface. There is no tray, so the app writes its state to
//! `status.json` under `$XDG_RUNTIME_DIR/jisuno/` (or `~/.local/state/jisuno/`
//! when that is unset) every time it changes.
//!
//! Two readers use it:
//!
//! * the Omarchy bar item (`crates/jisuno/omarchy-plugin`) watches the file;
//! * a waybar custom module runs `jisuno ctl status --waybar`, which prints
//!   it, and refreshes on `SIGRTMIN+8` ([`signal_waybar`]).
//!
//! `text` is the same glyph in every state, so a waybar module never changes
//! width; `class` and `tooltip` carry the state. The document holds no
//! dictated text.

use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde_json::{json, Value};

use crate::hyprctl;
use crate::status_item::{BarView, IconState};

/// Realtime signal waybar listens on for custom modules (`signal: 8`).
const WAYBAR_SIGNAL: &str = "-RTMIN+8";

/// Timeout for the `pkill` call; it returns at once.
const SIGNAL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// The waveform glyph of the Nerd Fonts (`nf-md-waveform`).
const WAVE_GLYPH: &str = "\u{f147d}";

/// The state's name in `state` and in the CSS classes.
fn state_name(state: IconState) -> &'static str {
    match state {
        IconState::Ready => "ready",
        IconState::NotLoaded => "unloaded",
        IconState::Listening => "listening",
        IconState::Working => "working",
    }
}

/// Pure: the JSON document (`status.json`, `ctl status --waybar`).
pub fn to_json(view: &BarView) -> Value {
    let state = state_name(view.icon);
    let mut classes = vec![state];
    if view.need.is_some() {
        classes.push("attention");
    }
    if view.key_paused {
        classes.push("paused");
    }
    json!({
        // Tells a reader whether the file outlived a crash.
        "pid": std::process::id(),
        "text": WAVE_GLYPH,
        "tooltip": view.label(),
        "class": classes,
        "state": state,
        "headline": view.headline,
        "detail": view.detail,
        "key": view.key,
        "model_loaded": view.model_loaded,
        "model_present": view.model_present,
        "need": view.need.as_ref().map(|need| json!({
            "title": need.title,
            "text": need.text,
            "button": need.button,
            "fix": need.fix,
        })),
    })
}

/// `$XDG_RUNTIME_DIR/jisuno/status.json`, else `~/.local/state/jisuno/status.json`
/// (the fallback `ipc.rs` uses for its socket). `None` when neither
/// `XDG_RUNTIME_DIR` nor `HOME` is set. The temp dir is never used: other
/// users can plant files there.
pub fn status_path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    let home = std::env::var_os("HOME").map(PathBuf::from);
    status_path_for(runtime.as_deref(), home.as_deref())
}

/// Pure form of [`status_path`].
fn status_path_for(runtime_dir: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    match runtime_dir.filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => Some(dir.join("jisuno").join("status.json")),
        None => home
            .filter(|dir| !dir.as_os_str().is_empty())
            .map(|dir| dir.join(".local/state/jisuno/status.json")),
    }
}

/// Create `dir` (and its missing parent) if needed. The directory itself is
/// created with mode 0700, so no other user can write into it.
fn ensure_private_dir(dir: &Path) -> Result<()> {
    if let Some(base) = dir.parent() {
        std::fs::create_dir_all(base).with_context(|| format!("creating {}", base.display()))?;
    }
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(error) => Err(error).with_context(|| format!("creating {}", dir.display())),
    }
}

/// Write the document to `path` atomically (temp file, then rename), so a
/// reader never sees a half-written one.
fn write_status(path: &Path, view: &BarView) -> Result<()> {
    let parent = path
        .parent()
        .context("status path has no parent directory")?;
    ensure_private_dir(parent)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, to_json(view).to_string())
        .with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

/// Send `SIGRTMIN+8` to waybar. Failure (no waybar, no pkill) is ignored.
fn signal_waybar() {
    let _ = hyprctl::run_quiet("pkill", &[WAYBAR_SIGNAL, "waybar"], None, SIGNAL_TIMEOUT);
}

/// Write `view` and tell waybar. The signal goes out on its own thread: this
/// runs on the UI thread the moment a dictation starts.
pub(crate) fn publish(view: &BarView) {
    match status_path() {
        Some(path) => {
            if let Err(error) = write_status(&path, view) {
                eprintln!("jisuno: status.json not written: {error:#}");
            }
        }
        None => {
            eprintln!("jisuno: status.json not written: neither XDG_RUNTIME_DIR nor HOME is set")
        }
    }
    std::thread::spawn(signal_waybar);
}

/// Remove the document when the app quits: no file means not running.
pub(crate) fn clear() {
    if let Some(path) = status_path() {
        let _ = std::fs::remove_file(path);
    }
    signal_waybar();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::status_item::BarNeed;

    fn view(icon: IconState) -> BarView {
        BarView {
            icon,
            headline: "Ready".into(),
            detail: "Nemotron is in memory".into(),
            key: "Right Alt".into(),
            model_loaded: true,
            model_present: true,
            ..BarView::default()
        }
    }

    #[test]
    fn the_glyph_never_changes_with_the_state() {
        let states = [
            (IconState::Ready, "ready"),
            (IconState::NotLoaded, "unloaded"),
            (IconState::Listening, "listening"),
            (IconState::Working, "working"),
        ];
        for (state, name) in states {
            let value = to_json(&view(state));
            assert_eq!(value["text"], WAVE_GLYPH);
            assert_eq!(value["state"], name);
            assert_eq!(value["class"], json!([name]));
        }
    }

    #[test]
    fn a_need_travels_with_its_button() {
        let mut view = view(IconState::Ready);
        view.need = Some(BarNeed {
            title: "Superwhisper has the dictation key".into(),
            text: "Omarchy is set to use it.".into(),
            button: "Use Jisuno".into(),
            fix: "connect-key".into(),
        });
        let value = to_json(&view);
        assert_eq!(value["class"], json!(["ready", "attention"]));
        assert_eq!(value["need"]["button"], "Use Jisuno");
        assert_eq!(value["need"]["fix"], "connect-key");
        assert_eq!(value["tooltip"], "Jisuno, needs you");
        assert!(to_json(&self::view(IconState::Ready))["need"].is_null());
    }

    #[test]
    fn status_path_prefers_runtime_dir_then_state_dir() {
        assert_eq!(
            status_path_for(
                Some(Path::new("/run/user/1000")),
                Some(Path::new("/home/u"))
            ),
            Some(PathBuf::from("/run/user/1000/jisuno/status.json"))
        );
        for runtime in [None, Some(Path::new(""))] {
            assert_eq!(
                status_path_for(runtime, Some(Path::new("/home/u"))),
                Some(PathBuf::from("/home/u/.local/state/jisuno/status.json"))
            );
        }
        assert_eq!(status_path_for(None, None), None);
        assert_eq!(status_path_for(None, Some(Path::new(""))), None);
    }

    #[test]
    fn writes_replace_the_file_in_a_private_dir() {
        use std::os::unix::fs::PermissionsExt;

        let dir = std::env::temp_dir().join(format!("jisuno-status-test-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let path = dir.join("jisuno").join("status.json");
        write_status(&path, &view(IconState::Ready)).unwrap();
        write_status(&path, &view(IconState::Listening)).unwrap();
        let read: Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(read["state"], "listening");
        assert!(!path.with_extension("json.tmp").exists());
        let mode = std::fs::metadata(path.parent().unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o700);
        std::fs::remove_dir_all(&dir).ok();
    }
}
