//! The Setup window (`app-ui.md` §6): the first run, one step at a time.
//!
//! Pure: no GPUI dependency, so Linux CI builds and tests this module. The
//! GPUI view (`setup_view`) renders [`SetupModel`] and emits
//! [`SetupIntent`]s. The host re-checks the system live, so a step finishes by
//! itself when the user turns a switch on.

use crate::popover_model::RecentItem;
use crate::speech_model::{ModelFacts, ModelId};
use crate::status_model::{Fix, ModelPresence, Need, Status, System};

/// One step, in the order the window shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SetupStep {
    Model,
    /// macOS.
    Microphone,
    /// macOS.
    Accessibility,
    /// Linux: the typing tool and the dictation key.
    Connect,
    TryIt,
}

impl SetupStep {
    /// The step's title while it waits or is open.
    pub fn title(self, system: System) -> &'static str {
        match (self, system) {
            (Self::Model, _) => "Get the speech model",
            (Self::Microphone, _) => "Let Jisuno hear you",
            (Self::Accessibility, _) => "Let Jisuno type for you",
            (Self::Connect, System::Omarchy) => "Connect Jisuno to Omarchy",
            (Self::Connect, _) => "Connect Jisuno to Hyprland",
            (Self::TryIt, _) => "Try it",
        }
    }

    /// The step's title once it is done.
    pub fn done_title(self, system: System) -> &'static str {
        match (self, system) {
            (Self::Model, _) => "Speech model",
            (Self::Microphone, _) => "Microphone allowed",
            (Self::Accessibility, _) => "Accessibility allowed",
            (Self::Connect, System::Omarchy) => "Connected to Omarchy",
            (Self::Connect, _) => "Connected to Hyprland",
            (Self::TryIt, _) => "It works",
        }
    }
}

/// How a step looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    /// The model step while its download runs: the next step is open already.
    Downloading(u32),
    /// The open one.
    Open,
    /// Not reached yet; a click opens it.
    Waiting,
}

/// What Connect does on this Linux desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectPlan {
    /// Omarchy: Connect writes `files` and switches Omarchy's dictation tool.
    Omarchy { files: Vec<String> },
    /// Plain Hyprland: Connect writes the binds and loads them; `line` in
    /// `hyprland.conf` keeps them after a restart.
    Hyprland { line: String },
}

/// What the Setup window draws.
#[derive(Debug, Clone, PartialEq)]
pub struct SetupModel {
    pub status: Status,
    /// The selected speech model, and what the cards say about each.
    pub selected: ModelId,
    pub facts: Vec<ModelFacts>,
    /// Why the last download failed; cleared when a new one starts.
    pub download_error: Option<String>,
    /// The step the user opened by hand, until it is done.
    pub focus: Option<SetupStep>,
    pub connect: ConnectPlan,
    /// The list of files is open.
    pub files_open: bool,
    /// Why Connect failed.
    pub connect_error: Option<String>,
    /// Text dictated into the try box.
    pub tried: Option<RecentItem>,
    pub login_item: bool,
}

impl SetupModel {
    pub fn steps(&self) -> &'static [SetupStep] {
        match self.status.system {
            System::MacOs => &[
                SetupStep::Model,
                SetupStep::Microphone,
                SetupStep::Accessibility,
                SetupStep::TryIt,
            ],
            System::Omarchy | System::Linux => {
                &[SetupStep::Model, SetupStep::Connect, SetupStep::TryIt]
            }
        }
    }

    pub fn done(&self, step: SetupStep) -> bool {
        let needs = &self.status.needs;
        match step {
            SetupStep::Model => self.status.model.downloaded(),
            SetupStep::Microphone => !needs.iter().any(|n| matches!(n, Need::Microphone { .. })),
            SetupStep::Accessibility => !needs.contains(&Need::Accessibility),
            SetupStep::Connect => needs.is_empty(),
            SetupStep::TryIt => self.tried.is_some(),
        }
    }

    fn downloading(&self) -> Option<u32> {
        match self.status.model {
            ModelPresence::Downloading { percent } => Some(percent),
            ModelPresence::Cancelling => Some(0),
            _ => None,
        }
    }

    /// The open step: the one the user chose, else the first unfinished one. A
    /// running download counts as moving on.
    pub fn current(&self) -> Option<SetupStep> {
        if let Some(step) = self.focus.filter(|step| !self.done(*step)) {
            return Some(step);
        }
        self.steps().iter().copied().find(|step| {
            !self.done(*step) && !(*step == SetupStep::Model && self.downloading().is_some())
        })
    }

    pub fn state(&self, step: SetupStep) -> StepState {
        if self.done(step) {
            return StepState::Done;
        }
        if let (SetupStep::Model, Some(percent)) = (step, self.downloading()) {
            return StepState::Downloading(percent);
        }
        if self.current() == Some(step) {
            StepState::Open
        } else {
            StepState::Waiting
        }
    }

    /// Steps left before the try-out.
    pub fn left(&self) -> usize {
        self.steps()
            .iter()
            .filter(|step| **step != SetupStep::TryIt && !self.done(**step))
            .count()
    }

    pub fn finished(&self) -> bool {
        self.left() == 0 && self.tried.is_some()
    }

    /// The footer line while steps are left.
    pub fn left_line(&self) -> &'static str {
        match self.left() {
            0 => "Last one",
            1 => "One step left, then try it",
            2 => "Two steps left, then try it",
            _ => "Three steps left, then try it",
        }
    }

    pub fn size_of(&self, id: ModelId) -> String {
        self.facts
            .iter()
            .find(|facts| facts.id == id)
            .map(ModelFacts::size_text)
            .unwrap_or_default()
    }

    /// A first run on `system`.
    pub fn sample(system: System) -> Self {
        let mut status = Status::sample(system);
        status.model = ModelPresence::NotDownloaded;
        status.needs = match system {
            System::MacOs => vec![Need::Microphone { refused: false }, Need::Accessibility],
            System::Omarchy => vec![Need::DictationKey {
                other: Some("Superwhisper".into()),
            }],
            System::Linux => vec![Need::DictationKey { other: None }],
        };
        Self {
            status,
            selected: ModelId::NemotronStreamingInt8,
            facts: ModelFacts::samples(),
            download_error: None,
            focus: None,
            connect: match system {
                System::Linux => ConnectPlan::Hyprland {
                    line: "source = ~/.config/hypr/jisuno.conf".into(),
                },
                System::MacOs | System::Omarchy => ConnectPlan::Omarchy {
                    files: vec![
                        "~/.local/bin/omarchy-dictation-jisuno".into(),
                        "~/.config/jisuno/shortcuts.lua".into(),
                    ],
                },
            },
            files_open: false,
            connect_error: None,
            tried: None,
            login_item: false,
        }
    }
}

/// Typed intents the host performs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupIntent {
    /// Open a step by hand.
    Focus(SetupStep),
    PickModel(ModelId),
    Fix(Fix),
    ToggleFiles,
    /// Give the dictation key back to the tool that had it.
    UndoConnect,
    CopyLine(String),
    SetLoginItem(bool),
    Close,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_open_one_after_the_other() {
        let mut model = SetupModel::sample(System::MacOs);
        assert_eq!(model.current(), Some(SetupStep::Model));
        assert_eq!(model.left_line(), "Three steps left, then try it");
        // A running download moves on by itself.
        model.status.model = ModelPresence::Downloading { percent: 12 };
        assert_eq!(model.state(SetupStep::Model), StepState::Downloading(12));
        assert_eq!(model.current(), Some(SetupStep::Microphone));
        model.status.needs = vec![Need::Accessibility];
        assert_eq!(model.current(), Some(SetupStep::Accessibility));
        model.status.needs.clear();
        assert_eq!(model.current(), Some(SetupStep::TryIt));
        assert!(!model.finished());
        model.status.model = ModelPresence::Cold;
        model.tried = Some(RecentItem::default());
        assert_eq!(model.current(), None);
        assert!(model.finished());
    }

    #[test]
    fn a_step_opened_by_hand_stays_open_until_it_is_done() {
        let mut model = SetupModel::sample(System::MacOs);
        model.focus = Some(SetupStep::Accessibility);
        assert_eq!(model.state(SetupStep::Accessibility), StepState::Open);
        assert_eq!(model.state(SetupStep::Model), StepState::Waiting);
        model.status.needs = vec![Need::Microphone { refused: false }];
        assert_eq!(model.state(SetupStep::Accessibility), StepState::Done);
        assert_eq!(model.current(), Some(SetupStep::Model));
    }

    #[test]
    fn linux_connects_in_one_step() {
        let mut model = SetupModel::sample(System::Omarchy);
        assert_eq!(model.steps().len(), 3);
        assert_eq!(model.left(), 2);
        model.status.needs.insert(0, Need::TextTools);
        assert!(!model.done(SetupStep::Connect));
        model.status.needs.clear();
        assert!(model.done(SetupStep::Connect));
        assert_eq!(model.left_line(), "One step left, then try it");
    }
}
