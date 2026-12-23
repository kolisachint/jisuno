//! What the system still has to allow, and the buttons that fix it.
//!
//! Rules (`docs/design/app-ui.md` §6): nothing is asked at launch, only the
//! press of a button asks, and something that works is never asked about
//! again. [`AppState::poll_access`] looks at the system once a second and
//! keeps the list of [`Need`]s that Setup, the panel, the bar item and
//! Settings share.
//!
//! macOS: a running key tap proves that Accessibility is on. When Accessibility
//! goes away under a running tap, the tap is stopped at once: macOS can stop
//! taking input otherwise. Linux: the checks run `hyprctl` and Omarchy
//! helpers, so they run on a thread.

#[cfg(target_os = "linux")]
use std::sync::mpsc;
use std::time::{Duration, Instant};

use gpui::App;
#[cfg(any(target_os = "macos", test))]
use jisuno_platform::permissions::PermissionState;
use jisuno_platform::permissions::{self, Pane};
use jisuno_ui::hud_model::{HudState, Problem};
use jisuno_ui::status_model::{Fix, Need, System};

use super::model::model_id_part;
use super::state::AppState;
#[cfg(target_os = "linux")]
use crate::hyprland_setup::{self, KeyOwner};
use crate::saved_state::SavedState;

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `CFBundleIdentifier` in `packaging/Info.plist`.
const BUNDLE_ID: &str = "dev.kolisachint.jisuno";

/// How often the system is checked.
const CHECK_EVERY: Duration = Duration::from_secs(1);
/// Linux with no Jisuno window open: a check runs three programs.
#[cfg(target_os = "linux")]
const CHECK_EVERY_IN_BACKGROUND: Duration = Duration::from_secs(15);

#[cfg(target_os = "linux")]
enum AccessEvent {
    Checked(Vec<Need>),
    /// Connect or Undo is done, or why it failed.
    Connected(Result<(), String>),
}

pub(crate) struct Access {
    /// What is missing, in the order Jisuno asks for it.
    pub(crate) needs: Vec<Need>,
    /// This is the first run of a new version: macOS may have dropped the
    /// permissions because of it.
    pub(crate) updated_to: Option<String>,
    /// Why Connect failed; cleared when it runs again.
    pub(crate) connect_error: Option<String>,
    /// Everything was allowed at the last check. When that ends, macOS users
    /// see the panel once.
    had_access: bool,
    /// macOS showed its Accessibility question in this run. It leads to System
    /// Settings; a second press opens them directly.
    asked_accessibility: bool,
    /// macOS trusted this process at the last check.
    #[cfg(target_os = "macos")]
    trusted: bool,
    /// A press of the dictation key arrived in this run (Linux).
    key_works: bool,
    checked_at: Option<Instant>,
    #[cfg(target_os = "linux")]
    thread: AccessThread,
}

/// The checks, Connect and Undo run on threads, one at a time.
#[cfg(target_os = "linux")]
struct AccessThread {
    busy: bool,
    tx: mpsc::Sender<AccessEvent>,
    rx: mpsc::Receiver<AccessEvent>,
}

#[cfg(target_os = "linux")]
impl AccessThread {
    fn run(&mut self, work: impl FnOnce() -> AccessEvent + Send + 'static) {
        self.busy = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(work());
        });
    }
}

impl Access {
    pub(crate) fn new(first_run: bool) -> Self {
        let saved = SavedState::load();
        let updated = !first_run && saved.version.as_deref() != Some(VERSION);
        SavedState::update(|state| state.version = Some(VERSION.into()));
        #[cfg(target_os = "linux")]
        let thread = {
            let (tx, rx) = mpsc::channel();
            AccessThread {
                busy: false,
                tx,
                rx,
            }
        };
        Self {
            needs: Vec::new(),
            updated_to: updated.then(|| VERSION.into()),
            connect_error: None,
            had_access: saved.had_access || updated,
            asked_accessibility: false,
            #[cfg(target_os = "macos")]
            trusted: false,
            key_works: false,
            checked_at: None,
            #[cfg(target_os = "linux")]
            thread,
        }
    }

    /// What the microphone needs, `None` when it is allowed.
    pub(crate) fn microphone(&self) -> Option<&Need> {
        self.needs
            .iter()
            .find(|need| matches!(need, Need::Microphone { .. }))
    }

    /// Look at the system on the next tick instead of at the next interval.
    pub(crate) fn check_soon(&mut self) {
        self.checked_at = None;
    }

    /// Run `work` on a thread and report it as [`AccessEvent::Connected`].
    #[cfg(target_os = "linux")]
    fn connect_with(&mut self, work: fn() -> anyhow::Result<()>) {
        self.connect_error = None;
        self.thread
            .run(move || AccessEvent::Connected(work().map_err(|e| format!("{e:#}"))));
    }
}

/// Which system this is, and with it which needs exist.
pub(crate) fn system() -> System {
    #[cfg(target_os = "linux")]
    {
        use std::sync::OnceLock;
        static OMARCHY: OnceLock<bool> = OnceLock::new();
        if *OMARCHY.get_or_init(hyprland_setup::on_omarchy) {
            System::Omarchy
        } else {
            System::Linux
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        System::MacOs
    }
}

/// macOS: the needs from the two checks. `keys` is true while a key tap runs:
/// that is the proof that Accessibility works, not what macOS says of it.
#[cfg(any(target_os = "macos", test))]
fn macos_needs(microphone: PermissionState, keys: bool) -> Vec<Need> {
    let microphone = match microphone {
        PermissionState::Granted => None,
        PermissionState::Denied => Some(Need::Microphone { refused: true }),
        PermissionState::NotDetermined => Some(Need::Microphone { refused: false }),
    };
    microphone
        .into_iter()
        .chain((!keys).then_some(Need::Accessibility))
        .collect()
}

#[cfg(target_os = "linux")]
fn linux_needs(text_tools: bool, key: KeyOwner) -> Vec<Need> {
    let key = match key {
        KeyOwner::Jisuno | KeyOwner::Unknown => None,
        KeyOwner::Nobody => Some(None),
        KeyOwner::Other(tool) => Some(Some(jisuno_platform::omarchy::tool_label(&tool))),
    };
    (!text_tools)
        .then_some(Need::TextTools)
        .into_iter()
        .chain(key.map(|other| Need::DictationKey { other }))
        .collect()
}

impl AppState {
    pub(crate) fn poll_access(&mut self, cx: &mut App) {
        #[cfg(target_os = "linux")]
        if !self.access_thread_is_free(cx) {
            return;
        }
        let every = self.check_access_every();
        let last = self.access.checked_at;
        if last.is_none_or(|at| at.elapsed() >= every) {
            self.access.checked_at = Some(Instant::now());
            self.check_access(cx);
        }
    }

    #[cfg(target_os = "macos")]
    fn check_access_every(&self) -> Duration {
        CHECK_EVERY
    }

    #[cfg(target_os = "linux")]
    fn check_access_every(&self) -> Duration {
        if self.any_window_open() {
            CHECK_EVERY
        } else {
            CHECK_EVERY_IN_BACKGROUND
        }
    }

    /// Take in what the thread found. False while it still works.
    #[cfg(target_os = "linux")]
    fn access_thread_is_free(&mut self, cx: &mut App) -> bool {
        while let Ok(event) = self.access.thread.rx.try_recv() {
            self.access.thread.busy = false;
            match event {
                AccessEvent::Checked(needs) => self.set_needs(cx, needs),
                AccessEvent::Connected(result) => {
                    match &result {
                        Ok(()) => self.log("dictation key: done"),
                        Err(e) => self.log(&format!("dictation key: {e}")),
                    }
                    self.access.connect_error = result.err();
                    self.access.check_soon();
                }
            }
        }
        !self.access.thread.busy
    }

    #[cfg(target_os = "linux")]
    fn check_access(&mut self, _cx: &mut App) {
        self.access.thread.run(|| {
            AccessEvent::Checked(linux_needs(
                permissions::text_tools_present(),
                hyprland_setup::key_owner(),
            ))
        });
    }

    #[cfg(target_os = "macos")]
    fn check_access(&mut self, cx: &mut App) {
        let trusted = permissions::accessibility() == PermissionState::Granted;
        if self.access.trusted && !trusted && self.tap.is_some() {
            self.log("Accessibility was switched off: stopping the key tap");
            self.stop_tap();
        } else if trusted && self.tap.is_none() {
            self.start_tap();
        }
        self.access.trusted = trusted;
        let microphone = if self.debug_wav.is_some() {
            PermissionState::Granted
        } else {
            permissions::microphone()
        };
        let needs = macos_needs(microphone, self.tap.is_some());
        self.set_needs(cx, needs);
    }

    fn set_needs(&mut self, cx: &mut App, needs: Vec<Need>) {
        if needs != self.access.needs {
            self.log(&format!("needs: {needs:?}"));
            self.access.needs = needs;
        }
        let has_access = self.access.needs.is_empty();
        if has_access {
            self.access.updated_to = None;
        }
        if has_access == self.access.had_access {
            return;
        }
        self.access.had_access = has_access;
        SavedState::update(|state| state.had_access = has_access);
        let window_open = self.setup_win.is_some() || self.panel.is_some();
        if cfg!(target_os = "macos") && !has_access && !window_open {
            // The hold key is dead without a word otherwise. Once: the bar
            // item keeps its dot.
            self.open_panel(cx);
        }
    }

    /// Linux: a press of the dictation key arrived, so the key works. No later
    /// check or launch may ask for it.
    pub(crate) fn note_key_works(&mut self) {
        if self.access.key_works {
            return;
        }
        self.access.key_works = true;
        self.access
            .needs
            .retain(|need| !matches!(need, Need::DictationKey { .. }));
        #[cfg(target_os = "linux")]
        std::thread::spawn(hyprland_setup::remember_key_works);
    }

    /// Do what a fix button says, from the overlay, the panel, Setup or
    /// Settings.
    pub(crate) fn perform_fix(&mut self, cx: &mut App, fix: Fix) {
        self.log(&format!("fix: {}", fix.id()));
        let done = match fix {
            Fix::Microphone => {
                // The question blocks until it is answered, so never on this
                // thread; the next check picks up the answer.
                std::thread::spawn(|| {
                    if let Err(e) = permissions::request_microphone() {
                        eprintln!("jisuno app: microphone question failed: {e:#}");
                    }
                });
                Ok(())
            }
            Fix::MicrophoneSettings => permissions::open_settings_pane(Pane::Microphone),
            Fix::Accessibility => self.ask_for_accessibility(cx),
            Fix::TextTools => install_text_tools(),
            Fix::ConnectKey => {
                self.connect_key();
                Ok(())
            }
            Fix::DownloadModel => {
                self.start_download(model_id_part(&self.model_name).to_string());
                Ok(())
            }
        };
        if let Err(e) = done {
            self.log(&format!("fix {}: {e:#}", fix.id()));
            self.show_ephemeral(
                cx,
                HudState::Problem(Problem::Notice(format!("{e}"))),
                "fix failed",
            );
        }
        self.access.check_soon();
    }

    fn ask_for_accessibility(&mut self, cx: &mut App) -> anyhow::Result<()> {
        if self.access.asked_accessibility {
            permissions::open_settings_pane(Pane::Accessibility)?;
        } else {
            self.access.asked_accessibility = true;
            // The entry of an earlier version can read "on" and do nothing.
            if self.access.updated_to.is_some() && jisuno_platform::login_item::in_app_bundle() {
                if let Err(e) = permissions::reset_accessibility(BUNDLE_ID) {
                    self.log(&format!("old Accessibility entry: {e:#}"));
                }
            }
            permissions::request_accessibility()?;
        }
        self.show_ephemeral(
            cx,
            HudState::Problem(Problem::Notice(
                "Turn on Jisuno in the Accessibility list. No restart needed".into(),
            )),
            "accessibility guide",
        );
        Ok(())
    }

    fn connect_key(&mut self) {
        #[cfg(target_os = "linux")]
        self.access.connect_with(hyprland_setup::connect);
    }

    /// Give the dictation key back to the tool that had it.
    pub(crate) fn undo_connect(&mut self) {
        self.access.key_works = false;
        #[cfg(target_os = "linux")]
        self.access.connect_with(hyprland_setup::undo);
    }
}

fn install_text_tools() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    {
        jisuno_platform::omarchy::install_text_tools()
    }
    #[cfg(not(target_os = "linux"))]
    {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macos_asks_only_for_what_is_missing() {
        use PermissionState::*;
        assert_eq!(macos_needs(Granted, true), []);
        assert_eq!(macos_needs(Granted, false), [Need::Accessibility]);
        assert_eq!(
            macos_needs(NotDetermined, false),
            [Need::Microphone { refused: false }, Need::Accessibility]
        );
        // macOS does not ask twice: only the switch in System Settings helps.
        assert_eq!(
            macos_needs(Denied, true),
            [Need::Microphone { refused: true }]
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_names_the_tool_that_has_the_key() {
        assert_eq!(linux_needs(true, KeyOwner::Jisuno), []);
        // Not Hyprland: nothing to ask about.
        assert_eq!(linux_needs(true, KeyOwner::Unknown), []);
        assert_eq!(
            linux_needs(false, KeyOwner::Other("superwhisper".into())),
            [
                Need::TextTools,
                Need::DictationKey {
                    other: Some("Superwhisper".into())
                }
            ]
        );
        assert_eq!(
            linux_needs(true, KeyOwner::Nobody),
            [Need::DictationKey { other: None }]
        );
    }
}
