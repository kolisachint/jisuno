//! First-run Welcome window view model (`app-ui.md` §6).
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module. The
//! GPUI view (`welcome_view`) renders [`WelcomeModel`] and emits
//! [`WelcomeIntent`]s; the app agent hosts it, performs the intents and feeds
//! updated models back. The window re-checks permissions live (every second
//! and on focus); starting does not wait for the model.
//!
//! macOS shows three permission rows. Linux (Hyprland) shows five steps:
//! Microphone, Text insertion (`wtype`), Hotkeys (Hyprland binds), the speech
//! model and a try-it line. The Linux facts come from [`LinuxSteps`].

use jisuno_logic::keybindings::Platform;

/// One of the three first-run permissions (§6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PermissionKind {
    Microphone,
    Accessibility,
    InputMonitoring,
}

impl PermissionKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Microphone => "Microphone",
            Self::Accessibility => "Accessibility",
            Self::InputMonitoring => "Input Monitoring",
        }
    }

    /// The reason caption under the permission name (§6).
    pub fn reason(self) -> &'static str {
        match self {
            Self::Microphone => "Records only while you hold a key.",
            Self::Accessibility => "Inserts text and moves windows.",
            Self::InputMonitoring => "Lets the hold keys work in every app.",
        }
    }

    /// The System Settings deep link (§6). Unverified on macOS 27.3 (§12).
    pub fn settings_link(self) -> &'static str {
        match self {
            Self::Microphone => "Privacy_Microphone",
            Self::Accessibility => "Privacy_Accessibility",
            Self::InputMonitoring => "Privacy_ListenEvent",
        }
    }
}

/// The three permissions in §6 order.
pub const PERMISSIONS: [PermissionKind; 3] = [
    PermissionKind::Microphone,
    PermissionKind::Accessibility,
    PermissionKind::InputMonitoring,
];

/// The hold key the Welcome "Try it" step names (the default dictation key).
pub const TRY_IT_KEY: &str = "Right ⌥";
/// The same key on Linux, where the keys are words (`Keybindings::display_on`).
pub const TRY_IT_KEY_LINUX: &str = "Right Alt";

/// The "Try it" step copy: the instruction, split so the key can be drawn as a key cap.
pub const TRY_IT_LEAD: &str = "Hold";
pub const TRY_IT_TAIL: &str = "and speak";

/// The package install line for the Text insertion step (Arch / Omarchy).
pub const TEXT_TOOLS_INSTALL: &str = "sudo pacman -S wtype wl-clipboard";

/// The hold key for `platform`, as the Try it step names it.
pub fn try_it_key(platform: Platform) -> &'static str {
    match platform {
        Platform::MacOs => TRY_IT_KEY,
        Platform::Linux => TRY_IT_KEY_LINUX,
    }
}

/// The "Try it" step's plain-text line, for tests and tooltips.
pub fn try_it_line(platform: Platform) -> String {
    format!("{TRY_IT_LEAD} {} {TRY_IT_TAIL}", try_it_key(platform))
}

/// The speech-model download progress (§6). The host fills `total_mb` from
/// the selected model's pinned sizes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadProgress {
    pub percent: u32,
    pub downloaded_mb: u32,
    pub total_mb: u32,
}

impl DownloadProgress {
    /// `Downloading 42% · 273 of 650 MB` (§6).
    pub fn line(&self) -> String {
        format!(
            "Downloading {}% · {} of {} MB",
            self.percent, self.downloaded_mb, self.total_mb
        )
    }
}

/// The Parakeet v3 download size in MB (§6); samples and unknown models.
pub const MODEL_TOTAL_MB: u32 = 650;

/// Welcome window height on macOS (three permission rows).
pub const MACOS_HEIGHT: f32 = 580.0;
/// Welcome window height on Linux (five steps).
pub const LINUX_HEIGHT: f32 = 720.0;

/// What the Linux Welcome steps show, from live checks. `hotkeys` is the
/// Hyprland bind check; `hyprland` says whether Hyprland is the compositor
/// (`HYPRLAND_INSTANCE_SIGNATURE`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LinuxSteps {
    /// A default input device exists.
    pub microphone: bool,
    /// `wtype` or `ydotool` is on `PATH`.
    pub text_insertion: bool,
    /// `hyprctl binds` runs `jisuno ctl`.
    pub hotkeys: bool,
    /// Hyprland is the running compositor.
    pub hyprland: bool,
    /// The bindings file exists (`jisuno.conf`, or `shortcuts.lua` on Omarchy).
    pub conf_written: bool,
    /// The bindings-file path, `~` for `$HOME`: `hypr/jisuno.conf` on
    /// stock Hyprland, `jisuno/shortcuts.lua` on Omarchy. Bare — never a
    /// `source = …` line or a parenthetical; the view adds `source = ` on
    /// stock, and Copy copies exactly what the mono row shows.
    pub source_line: String,
    /// The caption under the Hotkeys mono row: what to do with the line
    /// (add it to `hyprland.conf`, or reload on Omarchy).
    pub source_detail: String,
    /// The Omarchy lua layout is in use (binds live in `shortcuts.lua`).
    pub omarchy: bool,
}

impl LinuxSteps {
    /// The Hotkeys step is done when the binds are live. Off Hyprland the
    /// binds cannot be checked or written, so the step does not block
    /// starting; the user binds `jisuno ctl` in their compositor.
    pub fn hotkeys_done(&self) -> bool {
        self.hotkeys || !self.hyprland
    }

    /// Every blocking step is done (`Start Jisuno` is enabled).
    pub fn all_done(&self) -> bool {
        self.microphone && self.text_insertion && self.hotkeys_done()
    }

    /// The Hotkeys mono row, also the Copy target: the `source = …` line
    /// on stock Hyprland, the bare `shortcuts.lua` path on Omarchy (it
    /// loads itself — nothing to paste, and no suffix to leak into the
    /// clipboard).
    pub fn source_display(&self) -> String {
        if self.omarchy {
            self.source_line.clone()
        } else {
            format!("source = {}", self.source_line)
        }
    }
}

/// The Welcome window model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WelcomeModel {
    /// The platform whose steps the window shows.
    pub platform: Platform,
    /// macOS: in [`PERMISSIONS`] order.
    pub allowed: [bool; 3],
    /// Linux: the step checks (ignored on macOS).
    pub linux: LinuxSteps,
    /// The four config files + `schemas/` were written first (§6.1).
    pub files_written: bool,
    /// Display form of the config dir, `~` for `$HOME`
    /// (e.g. `~/.config/jisuno/`).
    pub config_path: String,
    /// The model file is fully downloaded.
    pub model_present: bool,
    /// A download in progress, if any.
    pub download: Option<DownloadProgress>,
    /// Short reason the last download failed (`Download failed: …`), shown
    /// while no download runs and the model is not installed.
    pub download_failed: Option<String>,
}

impl WelcomeModel {
    /// The window height for this model's platform, in points.
    pub fn window_height(&self) -> f32 {
        match self.platform {
            Platform::MacOs => MACOS_HEIGHT,
            Platform::Linux => LINUX_HEIGHT,
        }
    }

    /// `Start Jisuno` is enabled only when all three permissions are
    /// `Allowed` (§6 footer); on Linux when every blocking step is done.
    pub fn can_start(&self) -> bool {
        match self.platform {
            Platform::MacOs => self.allowed.iter().all(|allowed| *allowed),
            Platform::Linux => self.linux.all_done(),
        }
    }

    /// The footer caption when starting is blocked, if any.
    pub fn start_hint(&self) -> Option<&'static str> {
        if self.can_start() {
            return None;
        }
        Some(match self.platform {
            Platform::MacOs => "Allow the three permissions to start.",
            Platform::Linux => "Finish the first three steps to start.",
        })
    }

    /// The model section copy (§6.3).
    pub fn model_line(&self) -> (Option<&'static str>, String) {
        if let Some(download) = &self.download {
            (None, download.line())
        } else if self.model_present {
            (Some("ok"), "Downloaded".into())
        } else if let Some(reason) = &self.download_failed {
            (
                Some("caution"),
                format!("Download failed: {reason}. Press Download to try again."),
            )
        } else {
            (
                None,
                "Not downloaded. Dictation works once the download finishes.".into(),
            )
        }
    }

    /// A gallery/sample model: two permissions granted, files written, no
    /// model yet.
    pub fn sample() -> Self {
        Self {
            platform: Platform::MacOs,
            allowed: [true, true, false],
            linux: LinuxSteps::default(),
            files_written: true,
            config_path: "~/.config/jisuno/".into(),
            model_present: false,
            download_failed: None,
            download: None,
        }
    }

    /// A gallery/sample model mid-download with all permissions granted.
    pub fn sample_downloading() -> Self {
        Self {
            platform: Platform::MacOs,
            allowed: [true, true, true],
            linux: LinuxSteps::default(),
            files_written: true,
            config_path: "~/.config/jisuno/".into(),
            model_present: false,
            download_failed: None,
            download: Some(DownloadProgress {
                percent: 42,
                downloaded_mb: 273,
                total_mb: MODEL_TOTAL_MB,
            }),
        }
    }

    /// Linux sample on first run: the microphone and Hyprland are fine, but
    /// `wtype` is missing and the binds are not written yet.
    pub fn sample_linux() -> Self {
        Self {
            platform: Platform::Linux,
            allowed: [false; 3],
            linux: LinuxSteps {
                microphone: true,
                text_insertion: false,
                hotkeys: false,
                hyprland: true,
                conf_written: false,
                source_line: "~/.config/hypr/jisuno.conf".into(),
                source_detail: "Add this line to hyprland.conf after writing the config.".into(),
                omarchy: false,
            },
            files_written: true,
            config_path: "~/.config/jisuno/".into(),
            model_present: false,
            download_failed: None,
            download: None,
        }
    }

    /// The Linux sample on Omarchy: the lua layout is in use, so the
    /// Hotkeys row shows the bare `shortcuts.lua` path (no `source = …`,
    /// no suffix) with the reload caption.
    pub fn sample_linux_omarchy() -> Self {
        Self {
            platform: Platform::Linux,
            allowed: [false; 3],
            linux: LinuxSteps {
                microphone: true,
                text_insertion: true,
                hotkeys: false,
                hyprland: true,
                conf_written: true,
                source_line: "~/.config/jisuno/shortcuts.lua".into(),
                source_detail: "Written. Reload Hyprland to pick up the binds.".into(),
                omarchy: true,
            },
            files_written: true,
            config_path: "~/.config/jisuno/".into(),
            model_present: false,
            download_failed: None,
            download: None,
        }
    }

    /// Linux sample mid-download: every blocking step done, the binds written
    /// and waiting for the source line.
    pub fn sample_linux_downloading() -> Self {
        Self {
            platform: Platform::Linux,
            allowed: [false; 3],
            linux: LinuxSteps {
                microphone: true,
                text_insertion: true,
                hotkeys: false,
                hyprland: true,
                conf_written: true,
                source_line: "~/.config/hypr/jisuno.conf".into(),
                source_detail: "Written. Add this line to hyprland.conf, then reload Hyprland."
                    .into(),
                omarchy: false,
            },
            files_written: true,
            config_path: "~/.config/jisuno/".into(),
            model_present: false,
            download_failed: None,
            download: Some(DownloadProgress {
                percent: 42,
                downloaded_mb: 273,
                total_mb: MODEL_TOTAL_MB,
            }),
        }
    }
}

/// Typed intents the host must implement. The view never touches files or
/// the OS itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WelcomeIntent {
    /// Open the permission's System Settings pane (macOS).
    OpenPermissionPane(PermissionKind),
    DownloadModel,
    /// Close Welcome; the app moves to the menu bar.
    Start,
    /// Copy text to the clipboard (Linux: the install line, the bindings line).
    CopyText(String),
    /// Linux: write the bindings file (`jisuno.conf`, or `shortcuts.lua` on Omarchy).
    WriteHyprlandConfig,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_copy_matches_the_spec() {
        assert_eq!(
            PermissionKind::Microphone.reason(),
            "Records only while you hold a key."
        );
        assert_eq!(
            PermissionKind::Accessibility.reason(),
            "Inserts text and moves windows."
        );
        assert_eq!(
            PermissionKind::InputMonitoring.reason(),
            "Lets the hold keys work in every app."
        );
        assert_eq!(
            PermissionKind::InputMonitoring.settings_link(),
            "Privacy_ListenEvent"
        );
        assert_eq!(PERMISSIONS.len(), 3);
    }

    #[test]
    fn start_needs_all_three_permissions() {
        assert!(!WelcomeModel::sample().can_start());
        assert_eq!(
            WelcomeModel::sample().start_hint(),
            Some("Allow the three permissions to start.")
        );
        let mut ready = WelcomeModel::sample();
        ready.allowed = [true, true, true];
        assert!(ready.can_start());
        assert_eq!(ready.start_hint(), None);
    }

    #[test]
    fn try_it_step_names_the_hold_key_per_platform() {
        assert_eq!(try_it_line(Platform::MacOs), "Hold Right ⌥ and speak");
        assert_eq!(try_it_line(Platform::Linux), "Hold Right Alt and speak");
        assert_eq!(TRY_IT_KEY, "Right ⌥");
    }

    #[test]
    fn model_lines() {
        let fresh = WelcomeModel::sample();
        assert_eq!(
            fresh.model_line().1,
            "Not downloaded. Dictation works once the download finishes."
        );
        let downloading = WelcomeModel::sample_downloading();
        assert_eq!(
            downloading.model_line().1,
            "Downloading 42% · 273 of 650 MB"
        );
        let mut failed = WelcomeModel::sample();
        failed.download_failed = Some("could not reach the download server".into());
        assert_eq!(
            failed.model_line(),
            (
                Some("caution"),
                "Download failed: could not reach the download server. Press Download to try again."
                    .into()
            )
        );
        // A running download wins over an earlier failure; the installed
        // model wins over both.
        failed.download = Some(DownloadProgress {
            percent: 10,
            downloaded_mb: 65,
            total_mb: MODEL_TOTAL_MB,
        });
        assert_eq!(failed.model_line().1, "Downloading 10% · 65 of 650 MB");
        let mut done = WelcomeModel::sample();
        done.model_present = true;
        assert_eq!(done.model_line(), (Some("ok"), "Downloaded".into()));
        assert_eq!(MODEL_TOTAL_MB, 650);
    }

    #[test]
    fn linux_start_needs_mic_text_and_hotkeys() {
        let mut model = WelcomeModel::sample_linux();
        assert!(!model.can_start());
        assert_eq!(
            model.start_hint(),
            Some("Finish the first three steps to start.")
        );
        model.linux.text_insertion = true;
        assert!(!model.can_start(), "hotkeys still missing under Hyprland");
        model.linux.hotkeys = true;
        assert!(model.can_start());
        assert_eq!(model.start_hint(), None);
        model.linux.microphone = false;
        assert!(!model.can_start());
    }

    #[test]
    fn linux_hotkeys_do_not_block_off_hyprland() {
        let steps = LinuxSteps {
            microphone: true,
            text_insertion: true,
            hyprland: false,
            ..LinuxSteps::default()
        };
        assert!(steps.hotkeys_done());
        assert!(steps.all_done());
        let under_hyprland = LinuxSteps {
            hyprland: true,
            ..steps
        };
        assert!(!under_hyprland.hotkeys_done());
    }

    #[test]
    fn linux_window_is_taller_than_macos() {
        assert_eq!(WelcomeModel::sample().window_height(), MACOS_HEIGHT);
        assert_eq!(WelcomeModel::sample_linux().window_height(), LINUX_HEIGHT);
        assert_eq!(MACOS_HEIGHT, 580.0);
    }

    #[test]
    fn install_line_names_both_packages() {
        assert_eq!(TEXT_TOOLS_INSTALL, "sudo pacman -S wtype wl-clipboard");
    }

    #[test]
    fn omarchy_copy_is_the_bare_path() {
        // Blocker regression: the `(loads automatically; …)` suffix used
        // to ride along into the clipboard. The Hotkeys Copy target on
        // Omarchy is the bare `shortcuts.lua` path.
        let model = WelcomeModel::sample_linux_omarchy();
        assert!(model.linux.omarchy);
        assert_eq!(model.linux.source_line, "~/.config/jisuno/shortcuts.lua");
        assert_eq!(
            model.linux.source_display(),
            "~/.config/jisuno/shortcuts.lua"
        );
        assert!(!model.linux.source_display().contains('('));
        assert_eq!(
            model.linux.source_detail,
            "Written. Reload Hyprland to pick up the binds."
        );
    }

    #[test]
    fn stock_source_row_keeps_the_source_line() {
        let model = WelcomeModel::sample_linux();
        assert!(!model.linux.omarchy);
        assert_eq!(
            model.linux.source_display(),
            "source = ~/.config/hypr/jisuno.conf"
        );
        assert_eq!(
            model.linux.source_detail,
            "Add this line to hyprland.conf after writing the config."
        );
        let written = WelcomeModel::sample_linux_downloading();
        assert_eq!(
            written.linux.source_detail,
            "Written. Add this line to hyprland.conf, then reload Hyprland."
        );
    }

    #[test]
    fn macos_model_keeps_the_three_permission_gate() {
        // The Linux facts do not leak into the macOS gate.
        let mut model = WelcomeModel::sample();
        model.linux = LinuxSteps {
            microphone: true,
            text_insertion: true,
            hotkeys: true,
            hyprland: true,
            ..LinuxSteps::default()
        };
        assert!(!model.can_start());
    }
}
