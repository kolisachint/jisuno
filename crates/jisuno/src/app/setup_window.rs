//! The Setup window (`docs/design/app-ui.md` §6): the first run, one step at a
//! time, with a box to try the first dictation in.

use gpui::{App, Div};
use jisuno_ui::popover_model::RecentItem;
use jisuno_ui::setup_model::{ConnectPlan, SetupIntent, SetupModel, SetupStep};
use jisuno_ui::setup_view::setup_view;
use jisuno_ui::speech_model::ModelId;
use jisuno_ui::status_model::System;
use jisuno_ui::tokens::{Theme, SETUP_H, SETUP_W};

use super::access::system;
use super::config::SETTINGS;
use super::model::model_id_part;
use super::screen::{copy_to_clipboard, window_options, Emit, Screen, ScreenWindow};
use super::state::AppState;
use super::status::model_facts;

const TITLE: &str = "Set up Jisuno";

pub(crate) struct SetupHandle {
    window: ScreenWindow<SetupModel>,
    /// The step the user opened by hand.
    focus: Option<SetupStep>,
    files_open: bool,
    /// The last dictation into the try box.
    tried: Option<RecentItem>,
}

impl Screen for SetupModel {
    type Intent = SetupIntent;

    fn draw(&self, theme: &Theme, emit: Emit<SetupIntent>) -> Div {
        setup_view(self, theme, emit)
    }
}

impl AppState {
    pub(crate) fn open_setup(&mut self, cx: &mut App) {
        self.close_panel(cx, "setup");
        if let Some(setup) = &self.setup_win {
            self.raise(cx, &setup.window, TITLE);
            return;
        }
        self.access.check_soon();
        let opened = ScreenWindow::open(
            cx,
            gpui::WindowOptions {
                is_resizable: false,
                ..window_options(cx, TITLE, SETUP_W, SETUP_H)
            },
            self.setup_model(None),
            self.ui_theme(cx),
            self.setup_tx.clone(),
        );
        match opened {
            Ok(window) => {
                #[cfg(target_os = "macos")]
                cx.activate(true);
                self.log("setup open");
                self.setup_win = Some(SetupHandle {
                    window,
                    focus: None,
                    files_open: false,
                    tried: None,
                });
            }
            Err(e) => self.log(&format!("setup did not open: {e:#}")),
        }
    }

    fn setup_model(&self, open: Option<&SetupHandle>) -> SetupModel {
        SetupModel {
            status: self.ui_status(),
            selected: ModelId::from_file_id(model_id_part(&self.model_name))
                .unwrap_or(ModelId::ALL[0]),
            facts: model_facts(),
            download_error: self
                .download_errors
                .get(model_id_part(&self.model_name))
                .cloned(),
            focus: open.and_then(|open| open.focus),
            connect: connect_plan(),
            files_open: open.is_some_and(|open| open.files_open),
            connect_error: self.access.connect_error.clone(),
            tried: open.and_then(|open| open.tried.clone()),
            login_item: self.settings.login_item,
        }
    }

    pub(crate) fn drain_setup(&mut self, cx: &mut App) {
        let intents: Vec<SetupIntent> = self.setup_rx.try_iter().collect();
        for intent in intents {
            self.log(&format!("setup: {intent:?}"));
            match intent {
                SetupIntent::Focus(step) => {
                    if let Some(setup) = &mut self.setup_win {
                        setup.focus = Some(step);
                    }
                }
                SetupIntent::PickModel(id) => {
                    self.write_setting(cx, SETTINGS, "model", id.file_id().into());
                }
                SetupIntent::Fix(fix) => self.perform_fix(cx, fix),
                SetupIntent::ToggleFiles => {
                    if let Some(setup) = &mut self.setup_win {
                        setup.files_open = !setup.files_open;
                    }
                }
                SetupIntent::UndoConnect => self.undo_connect(),
                SetupIntent::CopyLine(line) => copy_to_clipboard(&line),
                SetupIntent::SetLoginItem(on) => {
                    self.write_setting(cx, SETTINGS, "login_item", on.into());
                }
                SetupIntent::Close => {
                    if let Some(setup) = self.setup_win.take() {
                        setup.window.close(cx);
                        self.log("setup closed");
                    }
                }
            }
        }
    }

    pub(crate) fn refresh_setup(&mut self, cx: &mut App) {
        let Some(setup) = &self.setup_win else {
            return;
        };
        let model = self.setup_model(Some(setup));
        if !setup.window.show(cx, model, self.ui_theme(cx)) {
            self.setup_win = None;
            self.log("setup closed");
        }
    }

    /// Setup has the keyboard: a dictation goes into its try box.
    pub(crate) fn setup_is_in_front(&self, cx: &mut App) -> bool {
        self.setup_win
            .as_ref()
            .is_some_and(|setup| setup.window.is_active(cx))
    }

    pub(crate) fn show_tried(&mut self, item: RecentItem) {
        if let Some(setup) = &mut self.setup_win {
            setup.tried = Some(item);
        }
    }
}

/// What the Connect step writes on this desktop.
fn connect_plan() -> ConnectPlan {
    #[cfg(target_os = "linux")]
    {
        use crate::hyprland_setup;
        if system() == System::Omarchy {
            ConnectPlan::Omarchy {
                files: hyprland_setup::files(),
            }
        } else {
            ConnectPlan::Hyprland {
                line: hyprland_setup::source_line().unwrap_or_default(),
            }
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        debug_assert_eq!(system(), System::MacOs);
        // macOS has no Connect step.
        ConnectPlan::Omarchy { files: Vec::new() }
    }
}
