//! One answer to "can I dictate now?", shared by the panel, the bar item,
//! Setup, Settings and the overlay: what Jisuno still needs from the system,
//! the state of the speech model, and the words and the button for each.
//!
//! Pure: no GPUI dependency. The host fills [`Status`] from live checks.

/// Semantic tone for badges, dots and notices; the views map it to a colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Ok,
    Warning,
    Caution,
    Accent,
    Soft,
}

/// Where Jisuno runs: it decides what can be missing and what the words are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    MacOs,
    /// Omarchy: its dictation switch and its bar can point at Jisuno.
    Omarchy,
    /// Any other Linux desktop.
    Linux,
}

/// One thing the system does not give Jisuno yet, in the order it asks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Need {
    /// macOS. `refused` means macOS will not ask again: only the switch in
    /// System Settings helps.
    Microphone { refused: bool },
    /// macOS: sees the hold key and types.
    Accessibility,
    /// Linux: `wtype` is missing.
    TextTools,
    /// Linux: the dictation key goes to `other`, or to nothing yet.
    DictationKey { other: Option<String> },
}

/// What a fix button does. The host performs it; nothing happens before the
/// press.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Fix {
    /// Let macOS ask for the microphone.
    Microphone,
    /// Open the Microphone list in System Settings.
    MicrophoneSettings,
    /// Open the Accessibility list, with Jisuno in it.
    Accessibility,
    /// Open a terminal with the install command.
    TextTools,
    /// Point the dictation key at Jisuno.
    ConnectKey,
    /// Download the selected speech model.
    DownloadModel,
}

impl Fix {
    pub const ALL: [Fix; 6] = [
        Fix::Microphone,
        Fix::MicrophoneSettings,
        Fix::Accessibility,
        Fix::TextTools,
        Fix::ConnectKey,
        Fix::DownloadModel,
    ];

    pub fn microphone(refused: bool) -> Self {
        if refused {
            Self::MicrophoneSettings
        } else {
            Self::Microphone
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Microphone => "Allow",
            Self::MicrophoneSettings => "Open System Settings",
            Self::Accessibility => "Turn on",
            Self::TextTools => "Install in a terminal",
            Self::ConnectKey => "Use Jisuno",
            Self::DownloadModel => "Download model",
        }
    }

    /// The name of the fix on the command line (`jisuno ctl fix <name>`), so a
    /// bar item can offer the same button.
    pub fn id(self) -> &'static str {
        match self {
            Self::Microphone => "microphone",
            Self::MicrophoneSettings => "microphone-settings",
            Self::Accessibility => "accessibility",
            Self::TextTools => "text-tools",
            Self::ConnectKey => "connect-key",
            Self::DownloadModel => "download-model",
        }
    }

    /// The fix that [`Self::id`] names.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|fix| fix.id() == id)
    }
}

impl Need {
    pub fn fix(&self) -> Fix {
        match self {
            Self::Microphone { refused } => Fix::microphone(*refused),
            Self::Accessibility => Fix::Accessibility,
            Self::TextTools => Fix::TextTools,
            Self::DictationKey { .. } => Fix::ConnectKey,
        }
    }

    /// The row name on the card, where macOS lists its permissions by name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Microphone { .. } => "Microphone",
            Self::Accessibility => "Accessibility",
            Self::TextTools => "Text tools",
            Self::DictationKey { .. } => "Dictation key",
        }
    }
}

/// The selected model: on disk, in memory, or on its way.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelPresence {
    NotDownloaded,
    Downloading {
        percent: u32,
    },
    /// A cancel was requested; the download thread is still winding down.
    Cancelling,
    /// Downloaded, not in memory. Loads on first use.
    Cold,
    Loading,
    /// In memory.
    Warm,
}

/// The model button of the panel and the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelAction {
    Download,
    CancelDownload,
    Load,
    Unload,
}

impl ModelAction {
    pub fn label(self) -> &'static str {
        match self {
            Self::Download => "Download model",
            Self::CancelDownload => "Cancel download",
            Self::Load => "Load model now",
            Self::Unload => "Unload model",
        }
    }
}

impl ModelPresence {
    /// The state in a word or two.
    pub fn line(self) -> (Tone, String) {
        match self {
            Self::NotDownloaded => (Tone::Caution, "Not downloaded".into()),
            Self::Downloading { percent } => (Tone::Warning, format!("Downloading {percent}%")),
            Self::Cancelling => (Tone::Warning, "Cancelling…".into()),
            Self::Cold => (Tone::Ok, "Ready, loads on first use".into()),
            Self::Loading => (Tone::Warning, "Loading…".into()),
            Self::Warm => (Tone::Ok, "Ready".into()),
        }
    }

    /// The button for this state, and whether it can be pressed.
    pub fn action(self) -> (ModelAction, bool) {
        match self {
            Self::NotDownloaded => (ModelAction::Download, true),
            Self::Downloading { .. } => (ModelAction::CancelDownload, true),
            Self::Cancelling => (ModelAction::CancelDownload, false),
            Self::Cold => (ModelAction::Load, true),
            Self::Loading => (ModelAction::Load, false),
            Self::Warm => (ModelAction::Unload, true),
        }
    }

    /// The model file is on disk.
    pub fn downloaded(self) -> bool {
        matches!(self, Self::Cold | Self::Loading | Self::Warm)
    }
}

/// The card that asks for what is missing: one title, one line, and a button
/// per row. `None` in a row means it is already allowed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedCard {
    pub title: String,
    pub text: String,
    pub rows: Vec<(&'static str, Option<Fix>)>,
}

/// Everything that decides whether dictation works right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub system: System,
    /// What is missing, in the order Jisuno asks for it.
    pub needs: Vec<Need>,
    /// macOS dropped the permissions because this version is new.
    pub updated_to: Option<String>,
    /// The app with an open password field, while macOS holds the keys back.
    pub key_paused_by: Option<String>,
    pub model: ModelPresence,
    /// The selected model's short name.
    pub model_name: String,
    /// The selected model's download size.
    pub model_size: String,
    /// The dictation key as the user reads it; `None` when none is set.
    pub dictate_key: Option<String>,
}

impl Status {
    /// The headline of the panel, the menu and Settings.
    pub fn headline(&self) -> (Tone, String) {
        if !self.needs.is_empty() {
            return (Tone::Warning, "Needs you".into());
        }
        if self.key_paused_by.is_some() {
            return (Tone::Caution, "Key paused".into());
        }
        match self.model {
            ModelPresence::Cold => (Tone::Ok, "Ready".into()),
            other => other.line(),
        }
    }

    /// The line under the headline: what the model is doing.
    pub fn detail(&self) -> String {
        match self.model {
            ModelPresence::NotDownloaded => {
                format!("Download the speech model once ({}).", self.model_size)
            }
            ModelPresence::Downloading { .. } | ModelPresence::Cancelling => {
                "You can keep working while it downloads.".into()
            }
            ModelPresence::Loading => "Loading the model".into(),
            ModelPresence::Cold => format!("{} loads when you first speak", self.model_name),
            ModelPresence::Warm => format!("{} is in memory", self.model_name),
        }
    }

    /// The bar item shows its dot: something only the user can do.
    pub fn needs_attention(&self) -> bool {
        !self.needs.is_empty() || self.model == ModelPresence::NotDownloaded
    }

    /// The card for what is missing; `None` when nothing is.
    pub fn need_card(&self) -> Option<NeedCard> {
        let first = self.needs.first()?;
        let mut rows: Vec<_> = self
            .needs
            .iter()
            .map(|need| (need.name(), Some(need.fix())))
            .collect();
        let (title, text) = match (first, &self.updated_to) {
            (Need::Microphone { .. } | Need::Accessibility, Some(version)) => {
                for name in ["Microphone", "Accessibility"] {
                    if rows.iter().all(|(row, _)| *row != name) {
                        rows.push((name, None));
                    }
                }
                (
                    "Allow Jisuno once more".into(),
                    format!(
                        "You updated to {version}, and macOS treats the new version as a new app."
                    ),
                )
            }
            (Need::Microphone { .. }, None) if self.needs.len() > 1 => (
                "Jisuno needs two permissions".into(),
                "It listens only while you hold the key, and types where your cursor is.".into(),
            ),
            (Need::Microphone { .. }, None) => (
                "The microphone is off for Jisuno".into(),
                "Jisuno can't hear you until it is back on.".into(),
            ),
            (Need::Accessibility, None) => (
                "Accessibility is off for Jisuno".into(),
                "macOS does not let Jisuno see the hold key or type for you.".into(),
            ),
            (Need::TextTools, _) => (
                "Jisuno can't type yet".into(),
                match self.system {
                    System::Omarchy => "The wtype tool is missing. Omarchy normally includes it.",
                    System::MacOs | System::Linux => "The wtype tool is missing.",
                }
                .into(),
            ),
            (Need::DictationKey { other }, _) => {
                let key = self.dictate_key.as_deref().unwrap_or("the dictation key");
                match other {
                    Some(other) => (
                        format!("{other} has the dictation key"),
                        format!("Omarchy is set to use {other}, so {key} does not reach Jisuno."),
                    ),
                    None => (
                        "Jisuno doesn't have the dictation key".into(),
                        format!(
                            "{} does not send {key} to Jisuno yet.",
                            if self.system == System::Omarchy {
                                "Omarchy"
                            } else {
                                "Hyprland"
                            }
                        ),
                    ),
                }
            }
        };
        Some(NeedCard { title, text, rows })
    }

    /// A ready app, for samples and tests.
    pub fn sample(system: System) -> Self {
        Self {
            system,
            needs: Vec::new(),
            updated_to: None,
            key_paused_by: None,
            model: ModelPresence::Warm,
            model_name: "Nemotron".into(),
            model_size: "1.05 GB".into(),
            dictate_key: Some(
                match system {
                    System::MacOs => "Right ⌥",
                    System::Omarchy | System::Linux => "Right Alt",
                }
                .into(),
            ),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_come_before_everything_else() {
        let mut status = Status::sample(System::MacOs);
        assert_eq!(status.headline(), (Tone::Ok, "Ready".into()));
        assert_eq!(status.need_card(), None);
        status.key_paused_by = Some("Terminal".into());
        assert_eq!(status.headline(), (Tone::Caution, "Key paused".into()));
        assert!(!status.needs_attention());
        status.needs = vec![Need::Accessibility];
        assert_eq!(status.headline(), (Tone::Warning, "Needs you".into()));
        assert!(status.needs_attention());
    }

    #[test]
    fn model_states_name_their_button() {
        let cases = [
            (ModelPresence::NotDownloaded, "Download model", true),
            (
                ModelPresence::Downloading { percent: 42 },
                "Cancel download",
                true,
            ),
            (ModelPresence::Cancelling, "Cancel download", false),
            (ModelPresence::Cold, "Load model now", true),
            (ModelPresence::Loading, "Load model now", false),
            (ModelPresence::Warm, "Unload model", true),
        ];
        for (presence, label, enabled) in cases {
            let (action, live) = presence.action();
            assert_eq!((action.label(), live), (label, enabled), "{presence:?}");
        }
        let mut status = Status::sample(System::MacOs);
        assert_eq!(status.detail(), "Nemotron is in memory");
        status.model = ModelPresence::Cold;
        assert_eq!(status.headline().1, "Ready");
        assert_eq!(status.detail(), "Nemotron loads when you first speak");
        status.model = ModelPresence::NotDownloaded;
        assert_eq!(status.detail(), "Download the speech model once (1.05 GB).");
        assert!(status.needs_attention());
    }

    #[test]
    fn a_first_run_names_both_permissions() {
        let mut status = Status::sample(System::MacOs);
        status.needs = vec![Need::Microphone { refused: false }, Need::Accessibility];
        let card = status.need_card().unwrap();
        assert_eq!(card.title, "Jisuno needs two permissions");
        assert_eq!(
            card.rows,
            [
                ("Microphone", Some(Fix::Microphone)),
                ("Accessibility", Some(Fix::Accessibility)),
            ]
        );
    }

    #[test]
    fn an_update_explains_itself_and_shows_what_is_still_allowed() {
        let mut status = Status::sample(System::MacOs);
        status.needs = vec![Need::Accessibility];
        status.updated_to = Some("0.4.0".into());
        let card = status.need_card().unwrap();
        assert_eq!(card.title, "Allow Jisuno once more");
        assert!(card.text.starts_with("You updated to 0.4.0"));
        assert_eq!(
            card.rows,
            [
                ("Accessibility", Some(Fix::Accessibility)),
                ("Microphone", None),
            ]
        );
    }

    #[test]
    fn a_refused_microphone_goes_to_system_settings() {
        let mut status = Status::sample(System::MacOs);
        status.needs = vec![Need::Microphone { refused: true }];
        let card = status.need_card().unwrap();
        assert_eq!(card.title, "The microphone is off for Jisuno");
        assert_eq!(card.rows[0].1.map(Fix::label), Some("Open System Settings"));
    }

    #[test]
    fn omarchy_names_the_tool_that_has_the_key() {
        let mut status = Status::sample(System::Omarchy);
        status.needs = vec![Need::DictationKey {
            other: Some("Superwhisper".into()),
        }];
        let card = status.need_card().unwrap();
        assert_eq!(card.title, "Superwhisper has the dictation key");
        assert_eq!(
            card.text,
            "Omarchy is set to use Superwhisper, so Right Alt does not reach Jisuno."
        );
        status.needs = vec![Need::DictationKey { other: None }];
        assert_eq!(
            status.need_card().unwrap().title,
            "Jisuno doesn't have the dictation key"
        );
    }
}
