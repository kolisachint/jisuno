//! The panel under the bar item (`app-ui.md` §4).
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module. The
//! GPUI view (`popover_view`) renders [`PopoverModel`] and emits
//! [`PopoverIntent`]s; the app hosts it, performs the intents and feeds
//! updated models back.

use crate::status_model::{Fix, ModelAction, ModelPresence, Need, Status, System};

/// One of the last dictations, kept in memory only.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RecentItem {
    pub text: String,
    /// Per-word confidence, aligned with the words of `text`: the unsure words
    /// keep their colour here.
    pub word_confidence: Vec<f32>,
    /// The text did not reach the app it was meant for.
    pub not_inserted: bool,
}

/// How many dictations the panel keeps.
pub const RECENT_MAX: usize = 5;

/// What the panel draws.
#[derive(Debug, Clone, PartialEq)]
pub struct PopoverModel {
    pub status: Status,
    /// The key that opens Settings, when one is set.
    pub settings_key: Option<String>,
    /// The permission list is open.
    pub access_open: bool,
    /// Newest first, at most [`RECENT_MAX`].
    pub recent: Vec<RecentItem>,
    /// Short confirmation (`Copied`), cleared by the host.
    pub toast: Option<String>,
}

impl PopoverModel {
    /// The names on the permission list once everything is allowed.
    pub fn access_names(&self) -> &'static [&'static str] {
        match self.status.system {
            System::MacOs => &["Microphone", "Accessibility"],
            System::Omarchy | System::Linux => &["Text tools", "Dictation key"],
        }
    }

    /// Ready, with a few dictations.
    pub fn sample(system: System) -> Self {
        Self {
            status: Status::sample(system),
            settings_key: Some(
                match system {
                    System::MacOs => "⌃⌥,",
                    System::Omarchy | System::Linux => "Ctrl+Alt+,",
                }
                .into(),
            ),
            access_open: false,
            recent: vec![
                RecentItem {
                    text: "Can we move the review to Thursday afternoon?".into(),
                    ..RecentItem::default()
                },
                RecentItem {
                    text: "Send the Kolhapur notes to Priya".into(),
                    word_confidence: vec![0.95, 0.97, 0.41, 0.9, 0.96, 0.62],
                    not_inserted: true,
                },
            ],
            toast: None,
        }
    }

    /// Nothing works yet: no model, and the system still has to allow Jisuno.
    pub fn sample_needs_you(system: System) -> Self {
        let mut model = Self::sample(system);
        model.recent.clear();
        model.status.model = ModelPresence::NotDownloaded;
        model.status.needs = match system {
            System::MacOs => vec![Need::Microphone { refused: false }, Need::Accessibility],
            System::Omarchy | System::Linux => vec![Need::DictationKey {
                other: Some("Superwhisper".into()),
            }],
        };
        model
    }
}

/// Typed intents the host performs. The view never touches files or the
/// system itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PopoverIntent {
    Fix(Fix),
    Model(ModelAction),
    ToggleAccess,
    /// Copy this dictation.
    CopyRecent(usize),
    OpenSettings,
    Quit,
    /// Esc in the panel (Linux key handler): close it.
    Dismiss,
}
