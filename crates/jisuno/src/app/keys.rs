//! The keys: the macOS event tap, the dictation key's edges, the shortcuts,
//! and the Esc bind Hyprland gets while Jisuno listens.
//!
//! macOS reads keys through [`KeyTap`]. Linux has no global key tap: Hyprland
//! binds run `jisuno ctl …`, which arrives as a [`HookRequest`].

use std::sync::{atomic::Ordering, Arc};

use gpui::App;
use jisuno_logic::hold::Input;
use jisuno_logic::hyprland::{session_bind_argv, session_unbind_argv, BindTarget};
use jisuno_logic::keybindings::{Command, Key, Keybindings, Modifier};
use jisuno_platform::keys::{keycode_name, Captured, KeyEvent, KeyTap, RightKey, TapConfig};

use super::socket::HookRequest;
use super::state::{AppState, SessionBind};
use crate::ipc::Window;

impl AppState {
    // --- Event tap (macOS) ---

    /// Start the event tap with the current bindings, or replace the running
    /// one. The old tap stays when the new one does not start.
    pub(crate) fn start_tap(&mut self) {
        if !cfg!(target_os = "macos") {
            return;
        }
        let machine = Arc::clone(&self.machine);
        let recording = Arc::clone(&self.tap_capture);
        let started = KeyTap::start(
            tap_config(&self.bindings, self.tap_capture.load(Ordering::SeqCst)),
            Arc::new(move |captured: Captured| {
                recording.load(Ordering::SeqCst)
                    || match captured {
                        Captured::Escape => machine
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .captures_escape(),
                        Captured::Chord(_) => true,
                    }
            }),
        );
        match started {
            Ok((tap, rx)) => {
                self.stop_tap();
                self.tap = Some(tap);
                self.tap_rx = Some(rx);
                self.tap_error = None;
                self.log("key tap started");
            }
            Err(e) => {
                // Tried again every second until it starts, so logged once.
                let error = format!("{e:#}");
                if self.tap_error.as_ref() != Some(&error) {
                    self.log(&format!("key tap did not start: {error}"));
                    self.tap_error = Some(error);
                }
            }
        }
    }

    pub(crate) fn stop_tap(&mut self) {
        self.tap_rx = None;
        if let Some(tap) = self.tap.take() {
            if let Err(e) = tap.shutdown() {
                self.log(&format!("key tap shutdown: {e:#}"));
            }
        }
    }

    /// The bindings changed, or a recording began or ended.
    pub(crate) fn restart_tap(&mut self) {
        if self.tap.is_some() {
            self.start_tap();
        }
    }

    pub(crate) fn drain_tap(&mut self, cx: &mut App) {
        let events: Vec<KeyEvent> = self
            .tap_rx
            .as_ref()
            .map(|rx| rx.try_iter().collect())
            .unwrap_or_default();
        for event in events {
            self.on_tap_event(cx, event);
        }
    }

    fn on_tap_event(&mut self, cx: &mut App, event: KeyEvent) {
        if self.tap_capture.load(Ordering::SeqCst) {
            let key = match event {
                KeyEvent::Chord(key) => Some(key),
                KeyEvent::HoldDown(side) => Some(Key::Hold(side.into())),
                KeyEvent::Escape => Key::parse("escape").ok(),
                KeyEvent::HoldUp(_) | KeyEvent::OtherKeyDown | KeyEvent::TapReenabled => None,
            };
            if let Some(key) = key {
                self.record_key(cx, key);
            }
            return;
        }
        match event {
            KeyEvent::HoldDown(key) if self.is_dictation_key(key) => self.begin_hold(cx),
            KeyEvent::HoldUp(key) if self.is_dictation_key(key) => {
                self.input(cx, Input::HoldUp, "up");
            }
            KeyEvent::HoldDown(_) | KeyEvent::HoldUp(_) => {}
            KeyEvent::OtherKeyDown => {
                // Other keys count, and are logged, only during a hold: the
                // log never records ordinary typing.
                if self.machine().in_session() {
                    self.input(cx, Input::OtherKeyDown, "other key");
                }
            }
            KeyEvent::Chord(key) => {
                if let Some(command) = self.bindings.lookup(&key, None) {
                    self.run_command(cx, command);
                }
            }
            KeyEvent::Escape => self.on_escape(cx),
            KeyEvent::TapReenabled => {
                self.log("key tap re-enabled: keys may have been missed");
                self.input(cx, Input::Resync, "resync");
            }
        }
    }

    fn is_dictation_key(&self, key: RightKey) -> bool {
        let key = Key::Hold(key.into());
        self.bindings
            .bindings
            .iter()
            .any(|b| b.hold && b.key == key && b.command == Command::Dictate)
    }

    fn on_escape(&mut self, cx: &mut App) {
        if self.machine().captures_escape() {
            self.input(cx, Input::Cancel, "cancel");
        } else {
            self.close_panel(cx, "esc");
        }
    }

    /// Run a shortcut. Dictation needs a hold and Cancel a dictation, so
    /// neither comes through here.
    fn run_command(&mut self, cx: &mut App, command: Command) {
        match command {
            Command::Warm => self.start_load(cx, "key"),
            Command::Unload => self.unload_model("key"),
            Command::Settings => self.open_settings(cx),
            Command::Menu => self.toggle_panel(cx),
            Command::Dictate | Command::Cancel => {}
        }
    }

    // --- Control socket (Hyprland binds, the Omarchy bar item, the CLI) ---

    pub(crate) fn drain_hook_requests(&mut self, cx: &mut App) {
        let requests: Vec<HookRequest> = self.hook_rx.try_iter().collect();
        for request in requests {
            self.log(&format!("socket: {request:?}"));
            match request {
                HookRequest::WarmModel => self.start_load(cx, "socket"),
                HookRequest::UnloadModel => self.unload_model("socket"),
                HookRequest::Dictate { down: true } => {
                    self.note_key_works();
                    self.begin_hold(cx);
                }
                HookRequest::Dictate { down: false } => {
                    self.input(cx, Input::HoldUp, "up");
                }
                HookRequest::Cancel => self.on_escape(cx),
                HookRequest::Open(Window::Settings) => self.open_settings(cx),
                HookRequest::Open(Window::Menu) => self.toggle_panel(cx),
                HookRequest::Open(Window::Setup) => self.open_setup(cx),
                HookRequest::Fix(fix) => self.perform_fix(cx, fix),
                HookRequest::CopyRecent(index) => self.copy_recent(index),
                HookRequest::Quit => self.quit_requested = true,
            }
        }
    }

    /// The first key of `command`.
    pub(crate) fn key_of(&self, command: Command) -> Option<Key> {
        self.bindings
            .bindings
            .iter()
            .find(|binding| binding.command == command)
            .map(|binding| binding.key.clone())
    }

    // --- Session binds (Linux) ---

    /// Linux: bind the `when: listening` keys (Esc) in Hyprland while Jisuno
    /// listens, and unbind them after it. On macOS the event tap sees them.
    pub(crate) fn sync_session_binds(&mut self) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let want = if self.listening.is_some() {
            session_binds(&self.bindings, session_target())
        } else {
            Vec::new()
        };
        if want == self.session_binds {
            return;
        }
        for old in std::mem::take(&mut self.session_binds) {
            self.run_hyprctl(&old.unbind);
        }
        for new in &want {
            self.run_hyprctl(&new.bind);
        }
        self.session_binds = want;
    }

    /// Run `hyprctl`, in order. Without Hyprland there is nothing to bind.
    fn run_hyprctl(&self, argv: &[String]) {
        #[cfg(target_os = "linux")]
        if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_some() {
            use jisuno_platform::hyprctl;
            use std::time::Duration;
            let args: Vec<&str> = argv.iter().map(String::as_str).collect();
            if let Err(e) = hyprctl::run_quiet("hyprctl", &args, None, Duration::from_secs(2)) {
                self.log(&format!("hyprctl {}: {e:#}", argv.join(" ")));
            }
        }
        #[cfg(not(target_os = "linux"))]
        let _ = argv;
    }
}

/// The words Hyprland takes binds in here, looked up once.
fn session_target() -> BindTarget {
    #[cfg(target_os = "linux")]
    {
        static TARGET: std::sync::OnceLock<BindTarget> = std::sync::OnceLock::new();
        *TARGET.get_or_init(crate::hyprland_setup::hyprctl_target)
    }
    #[cfg(not(target_os = "linux"))]
    {
        BindTarget::Conf
    }
}

/// The binds that are live only while Jisuno listens. A binary path that
/// Hyprland cannot hold gets none; `jisuno setup hyprland` reports it.
fn session_binds(bindings: &Keybindings, target: BindTarget) -> Vec<SessionBind> {
    let Ok(exe) = jisuno_platform::program::path() else {
        return Vec::new();
    };
    bindings
        .bindings
        .iter()
        .filter(|binding| binding.when.is_some())
        .filter_map(|binding| {
            Some(SessionBind {
                bind: session_bind_argv(binding, &exe, target).ok()??,
                unbind: session_unbind_argv(binding, target),
            })
        })
        .collect()
}

/// What the tap reports: the hold keys and the shortcuts. While a key is
/// recorded it reports every key.
fn tap_config(bindings: &Keybindings, recording: bool) -> TapConfig {
    if recording {
        return TapConfig {
            holds: RightKey::all().to_vec(),
            chords: every_chord(),
        };
    }
    let mut config = TapConfig {
        holds: Vec::new(),
        chords: Vec::new(),
    };
    for binding in &bindings.bindings {
        match &binding.key {
            Key::Hold(side) if binding.hold => config.holds.push(RightKey::from(*side)),
            Key::Chord { .. } if binding.when.is_none() => config.chords.push(binding.key.clone()),
            Key::Hold(_) | Key::Chord { .. } => {}
        }
    }
    config
}

/// Every known key with every combination of modifiers.
fn every_chord() -> Vec<Key> {
    const MODIFIERS: [Modifier; 4] = [
        Modifier::Ctrl,
        Modifier::Opt,
        Modifier::Shift,
        Modifier::Cmd,
    ];
    let mut chords = Vec::new();
    for name in (0..=255).filter_map(keycode_name) {
        for mask in 0..1 << MODIFIERS.len() {
            chords.push(Key::Chord {
                modifiers: MODIFIERS
                    .into_iter()
                    .enumerate()
                    .filter(|(bit, _)| mask & (1 << bit) != 0)
                    .map(|(_, modifier)| modifier)
                    .collect(),
                key: name.to_string(),
            });
        }
    }
    chords
}

#[cfg(test)]
mod tests {
    use super::*;
    use jisuno_logic::keybindings;

    #[test]
    fn the_tap_reports_the_hold_key_and_the_shortcuts() {
        let config = tap_config(&keybindings::defaults(), false);
        assert_eq!(config.holds, [RightKey::RightOption]);
        assert!(config
            .chords
            .contains(&Key::parse("ctrl+option+,").unwrap()));
        // Esc is reported on its own, and taken only while listening.
        assert!(!config.chords.contains(&Key::parse("escape").unwrap()));
    }

    #[test]
    fn a_recording_hears_every_key() {
        let config = tap_config(&keybindings::defaults(), true);
        assert_eq!(config.holds.len(), 4);
        for key in ["a", "ctrl+a", "ctrl+option+shift+cmd+f5", "cmd+space"] {
            assert!(config.chords.contains(&Key::parse(key).unwrap()), "{key}");
        }
    }

    #[test]
    fn only_esc_is_bound_while_listening() {
        let binds = session_binds(&keybindings::defaults(), BindTarget::Conf);
        assert_eq!(binds.len(), 1);
        assert_eq!(binds[0].unbind, ["keyword", "unbind", ",Escape"]);
        assert!(binds[0].bind[2].ends_with(" ctl cancel"));
    }
}
