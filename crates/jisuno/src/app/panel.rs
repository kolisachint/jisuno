//! The panel under the bar item (`docs/design/app-ui.md` §4).
//!
//! It closes on Esc, on a second click on the bar item, on a click outside,
//! and when another window takes the focus. On Omarchy the bar item brings its
//! own panel; `jisuno ctl menu` opens this one.

use std::time::{Duration, Instant};

use gpui::{
    hsla, point, prelude::*, px, size, App, Bounds, BoxShadow, Div, KeyDownEvent, Point,
    WindowBounds, WindowOptions,
};
use jisuno_logic::keybindings::{Command, Key};
use jisuno_ui::popover_model::{PopoverIntent, PopoverModel};
use jisuno_ui::popover_view::popover_view;
use jisuno_ui::status_model::ModelAction;
use jisuno_ui::tokens::{Theme, POPOVER_W, RADIUS_WINDOW};

use super::model::model_id_part;
use super::screen::{copy_to_clipboard, Emit, Screen, ScreenWindow};
use super::state::AppState;

/// How long `Copied` shows.
const TOAST_FOR: Duration = Duration::from_millis(1500);

/// The panel is as tall as what it shows. Its window is this tall and
/// transparent below the panel; a click there closes it.
const WINDOW_H: f32 = 680.0;

/// Gap between the panel and the screen's edge.
const MARGIN: f64 = 8.0;

/// Room for the shadow beside and below the panel. macOS only: its own window
/// shadow would follow the whole window, the empty part included. The Linux
/// panel is flat, like the other panels there.
const SHADOW: f32 = if cfg!(target_os = "macos") { 24.0 } else { 0.0 };

/// GPUI paints about three times the blur around the shape. Both shadows fade
/// out inside [`SHADOW`] and start below the window's top: cut off, they would
/// draw a box themselves.
fn shadow() -> Vec<BoxShadow> {
    [(13.0, 7.0, 0.24), (4.0, 2.0, 0.10)]
        .map(|(down, blur, alpha)| BoxShadow {
            color: hsla(0.0, 0.0, 0.0, alpha),
            offset: point(px(0.0), px(down)),
            blur_radius: px(blur),
            spread_radius: px(0.0),
            inset: false,
        })
        .into()
}

pub(crate) struct PanelHandle {
    window: ScreenWindow<PopoverModel>,
    /// It has had the keyboard: only then does losing it close the panel.
    /// AppKit reports a new panel as inactive for a moment.
    was_active: bool,
}

impl Screen for PopoverModel {
    type Intent = PopoverIntent;

    fn draw(&self, theme: &Theme, emit: Emit<PopoverIntent>) -> Div {
        let dismiss = emit.clone();
        gpui::div()
            .size_full()
            .on_any_mouse_down(move |_, window, cx| dismiss(PopoverIntent::Dismiss, window, cx))
            .px(px(SHADOW))
            .child(
                gpui::div()
                    .occlude()
                    .w(px(POPOVER_W))
                    .rounded(px(RADIUS_WINDOW))
                    .when(SHADOW > 0.0, |panel| panel.shadow(shadow()))
                    .child(popover_view(self, theme, emit)),
            )
    }

    fn on_key(&self, event: &KeyDownEvent) -> Option<PopoverIntent> {
        (event.keystroke.key == "escape").then_some(PopoverIntent::Dismiss)
    }
}

impl AppState {
    fn panel_model(&self) -> PopoverModel {
        PopoverModel {
            status: self.ui_status(),
            settings_key: self.key_of(Command::Settings).as_ref().map(Key::display),
            access_open: self.access_open,
            recent: self.recent.iter().cloned().collect(),
            toast: self
                .panel_toast
                .as_ref()
                .filter(|(_, at)| at.elapsed() < TOAST_FOR)
                .map(|(toast, _)| toast.clone()),
        }
    }

    pub(crate) fn toggle_panel(&mut self, cx: &mut App) {
        if self.panel.is_some() {
            self.close_panel(cx, "toggle");
        } else if same_click(self.panel_focus_closed_at.take(), Instant::now()) {
            // Mouse-down took the focus and closed the panel; this is the
            // mouse-up of that click.
            self.log("panel stays closed (same click)");
        } else {
            self.open_panel(cx);
        }
    }

    pub(crate) fn close_panel(&mut self, cx: &mut App, why: &str) {
        if let Some(panel) = self.panel.take() {
            panel.window.close(cx);
            self.log(&format!("panel closed ({why})"));
        }
    }

    pub(crate) fn open_panel(&mut self, cx: &mut App) {
        if self.panel.is_some() {
            return;
        }
        self.access_open = false;
        self.access.check_soon();
        let screen = Self::display_metrics(cx);
        // Under the bar item, right edges aligned. Its place is not known
        // right after launch, nor on Linux: then at the right of the bar.
        let width = f64::from(POPOVER_W);
        let furthest = (screen.width - width - MARGIN).max(MARGIN);
        let left = self.status.button_frame().map_or(furthest, |(x, _, w, _)| {
            (x + w - width).clamp(MARGIN, furthest)
        });
        let top = screen.usable_top as f32 + 4.0;
        let bounds = Bounds {
            origin: Point {
                x: px(left as f32 - SHADOW),
                y: px(top),
            },
            size: size(
                px(POPOVER_W + 2.0 * SHADOW),
                px((WINDOW_H + SHADOW).min(screen.height as f32 - top)),
            ),
        };
        let opened = ScreenWindow::open(
            cx,
            panel_options(bounds),
            self.panel_model(),
            self.ui_theme(cx),
            self.panel_tx.clone(),
        );
        match opened {
            Ok(window) => {
                // The panel floats above other apps; bringing Jisuno forward
                // as well gives it the keyboard at once, so Esc reaches it.
                #[cfg(target_os = "macos")]
                {
                    window.strip_frame(cx);
                    window.activate(cx);
                    cx.activate(true);
                }
                self.log("panel open");
                self.panel = Some(PanelHandle {
                    window,
                    was_active: false,
                });
            }
            Err(e) => self.log(&format!("panel did not open: {e:#}")),
        }
    }

    pub(crate) fn drain_panel(&mut self, cx: &mut App) {
        let intents: Vec<PopoverIntent> = self.panel_rx.try_iter().collect();
        for intent in intents {
            self.log(&format!("panel: {intent:?}"));
            match intent {
                PopoverIntent::Fix(fix) => self.perform_fix(cx, fix),
                PopoverIntent::Model(action) => self.run_model_action(cx, action),
                PopoverIntent::ToggleAccess => self.access_open = !self.access_open,
                PopoverIntent::CopyRecent(index) => self.copy_recent(index),
                PopoverIntent::OpenSettings => {
                    self.close_panel(cx, "settings");
                    self.open_settings(cx);
                }
                PopoverIntent::Quit => self.quit_requested = true,
                PopoverIntent::Dismiss => self.close_panel(cx, "dismissed"),
            }
        }
    }

    fn run_model_action(&mut self, cx: &mut App, action: ModelAction) {
        let selected = model_id_part(&self.model_name).to_string();
        match action {
            ModelAction::Download => self.start_download(selected),
            ModelAction::CancelDownload => self.cancel_download(&selected, "panel"),
            ModelAction::Load => self.start_load(cx, "panel"),
            ModelAction::Unload => self.unload_model("panel"),
        }
    }

    pub(crate) fn copy_recent(&mut self, index: usize) {
        if let Some(item) = self.recent.get(index) {
            copy_to_clipboard(&item.text);
            self.panel_toast = Some(("Copied".to_string(), Instant::now()));
        }
    }

    pub(crate) fn refresh_panel(&mut self, cx: &mut App) {
        let Some(panel) = self.panel.as_mut() else {
            return;
        };
        if panel.window.is_active(cx) {
            panel.was_active = true;
        } else if panel.was_active {
            self.close_panel(cx, "focus lost");
            self.panel_focus_closed_at = Some(Instant::now());
            return;
        }
        let (model, theme) = (self.panel_model(), self.ui_theme(cx));
        if let Some(panel) = &self.panel {
            panel.window.show(cx, model, theme);
        }
    }
}

/// How soon after a close by focus loss a click on the bar item is still the
/// click that caused it.
const SAME_CLICK: Duration = Duration::from_millis(400);

fn same_click(closed_at: Option<Instant>, now: Instant) -> bool {
    closed_at.is_some_and(|at| now.saturating_duration_since(at) < SAME_CLICK)
}

/// macOS: a pop-up panel. It is above every other window, on every Space, and
/// takes the keyboard without pulling the app in front out of focus, so
/// dictation still lands there once it closes.
#[cfg(target_os = "macos")]
fn panel_options(bounds: Bounds<gpui::Pixels>) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        titlebar: None,
        // It takes the keyboard once its frame is off (`strip_window_frame`).
        focus: false,
        kind: gpui::WindowKind::PopUp,
        is_movable: false,
        window_background: gpui::WindowBackgroundAppearance::Transparent,
        ..Default::default()
    }
}

/// Linux: a layer-shell surface at the top right, under the bar.
#[cfg(target_os = "linux")]
fn panel_options(bounds: Bounds<gpui::Pixels>) -> WindowOptions {
    use jisuno_ui::hud_layer::{layer_window_options, popover_layer_options};
    let layer = popover_layer_options(bounds.origin.y.to_f64() as f32, MARGIN as f32);
    WindowOptions {
        focus: true,
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..layer_window_options(layer, POPOVER_W, bounds.size.height.to_f64() as f32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_click_that_closed_the_panel_does_not_reopen_it() {
        let closed = Instant::now();
        assert!(same_click(Some(closed), closed));
        assert!(same_click(
            Some(closed),
            closed + SAME_CLICK - Duration::from_millis(1)
        ));
        assert!(!same_click(Some(closed), closed + SAME_CLICK));
        assert!(!same_click(None, closed));
    }
}
