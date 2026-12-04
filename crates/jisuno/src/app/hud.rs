//! HUD windows: listening/decoding/ephemeral show, hide, level refresh.
//!
//! Split from `app.rs` with no behavior change (step 1).

use std::time::{Duration, Instant};

use std::rc::Rc;

use gpui::{AnyWindowHandle, App};
use jisuno_logic::keybindings::Platform;
use jisuno_logic::settings;
use jisuno_platform::hud_placement::{
    hud_origin, menu_bar_height, mouse_position_gpui, HudSize, Screen,
};
#[cfg(target_os = "linux")]
use jisuno_ui::hud_layer::{open_hud_layer, LayerPlacement};
use jisuno_ui::hud_model::{
    render_model, HudIntent as UiIntent, HudState as UiHud, KeyLabels, Mode as UiMode,
};
use jisuno_ui::hud_view::{close_hud_window, update_hud_window, IntentCallback};
#[cfg(target_os = "macos")]
use jisuno_ui::hud_window::open_hud_window;
use jisuno_ui::tokens::{HUD_WINDOW_H, HUD_WINDOW_W};

use super::state::{AppState, HudWindow, LEVEL_HISTORY, LEVEL_HISTORY_MS};

/// Open the HUD for `state`, returning its window. macOS: the NSPanel at
/// `origin`. Linux: a layer-shell surface, top-centre, or at the cursor
/// (`origin`) in cursor mode.
fn open_hud(
    cx: &mut App,
    state: UiHud,
    origin: (f64, f64),
    keys: KeyLabels,
    on_intent: IntentCallback,
    cursor: bool,
) -> anyhow::Result<AnyWindowHandle> {
    #[cfg(target_os = "macos")]
    {
        let _ = cursor;
        open_hud_window(cx, state, origin, keys, Some(on_intent)).map(Into::into)
    }
    #[cfg(target_os = "linux")]
    {
        let placement = if cursor {
            LayerPlacement::At {
                left: origin.0 as f32,
                top: origin.1 as f32,
            }
        } else {
            LayerPlacement::TopCentre
        };
        open_hud_layer(cx, state, placement, keys, Some(on_intent)).map(Into::into)
    }
}

// --- HUD ---

impl AppState {
    // --- HUD ---

    pub(crate) fn hud_size() -> HudSize {
        HudSize {
            width: f64::from(HUD_WINDOW_W),
            height: f64::from(HUD_WINDOW_H),
        }
    }

    /// Key hints for the HUD, rendered for the running platform.
    pub(crate) fn hud_keys(&self) -> KeyLabels {
        KeyLabels::from_bindings(&self.bindings, Platform::current())
    }

    /// The HUD's button callback: presses travel back over a channel and the
    /// tick performs them (`drain_hud_intents`).
    pub(crate) fn hud_intent_callback(&self) -> IntentCallback {
        let tx = self.hud_intent_tx.clone();
        Rc::new(move |intent: UiIntent, _window, _cx| {
            let _ = tx.send(intent);
        })
    }

    pub(crate) fn display_metrics(cx: &App) -> Screen {
        let (mut width, mut height, mut top) = (1512.0, 982.0, 24.0);
        if let Some(display) = cx.primary_display() {
            width = display.bounds().size.width.to_f64();
            height = display.bounds().size.height.to_f64();
            top = display.visible_bounds().origin.y.to_f64();
        }
        // With an auto-hidden menu bar `visible_bounds` starts at 0; windows
        // must still open below the menu bar strip.
        let menu_bar_h = menu_bar_height();
        Screen {
            width,
            height,
            usable_top: top.max(menu_bar_h),
            menu_bar_h,
        }
    }

    pub(crate) fn hud_enabled(&self) -> bool {
        self.settings.hud != settings::Hud::Off
    }

    pub(crate) fn listening_state(&self) -> Option<UiHud> {
        let l = self.listening.as_ref()?;
        let loading = l.loading_since.map(|since| {
            let frac = since.elapsed().as_secs_f32() / 1.5;
            frac.clamp(0.0, 0.95)
        });
        // Live partial text (H4) only when the setting is on; the model
        // stores `None` otherwise.
        let partial = if self.settings.partials {
            l.partial.clone()
        } else {
            None
        };
        let countdown_ms = l.countdown_ms;
        let bluetooth = l.bluetooth_note;
        let missing_device = self.missing_device_note.clone();
        // Confidence is shown only when `hud_confidence` is on. `stable_len`
        // stays unset until a model reports its confirmed prefix.
        let (confidence, word_confidence) = if self.settings.hud_confidence {
            (l.confidence, l.word_confidence.clone())
        } else {
            (None, Vec::new())
        };
        if l.paused_since.is_some() {
            return Some(UiHud::Paused {
                mode: if l.dictate {
                    UiMode::Dictate
                } else {
                    UiMode::Command
                },
                elapsed_ms: l.elapsed_ms(std::time::Instant::now()),
            });
        }
        let level_history: Vec<f32> = self.level_history.iter().copied().collect();
        if l.dictate {
            Some(UiHud::ListeningDictate {
                level: l.level,
                hands_free: l.hands_free,
                loading,
                partial,
                countdown_ms,
                bluetooth,
                missing_device,
                confidence,
                word_confidence,
                stable_len: None,
                level_history,
            })
        } else {
            Some(UiHud::ListeningCommand {
                level: l.level,
                loading,
                partial,
                confidence,
                word_confidence,
                stable_len: None,
                level_history,
            })
        }
    }

    pub(crate) fn open_listening_hud(&mut self, cx: &mut App) {
        if !self.hud_enabled() {
            self.log("hud off — listening without a window");
            return;
        }
        let Some(origin) = self.hud_origin(cx) else {
            return;
        };
        let Some(state) = self.listening_state() else {
            return;
        };
        self.replace_hud(cx, state, origin, true);
    }

    pub(crate) fn hud_origin(&self, cx: &App) -> Option<(f64, f64)> {
        let screen = Self::display_metrics(cx);
        let mouse = if self.settings.hud == settings::Hud::Cursor {
            mouse_position_gpui(screen.height)
        } else {
            None
        };
        hud_origin(self.settings.hud, screen, Self::hud_size(), mouse)
    }

    pub(crate) fn replace_hud(
        &mut self,
        cx: &mut App,
        state: UiHud,
        origin: (f64, f64),
        sticky: bool,
    ) {
        if let Some(hud) = self.hud.take() {
            close_hud_window(hud.handle, cx);
        }
        match self.open_hud_window(cx, state.clone(), origin) {
            Ok(handle) => {
                self.hud = Some(HudWindow {
                    handle,
                    dismiss_at: None,
                    sticky,
                });
                self.log(&format!(
                    "hud open ({}, {})",
                    origin.0 as i64, origin.1 as i64
                ));
            }
            Err(e) => self.log(&format!("hud open failed: {e:#}")),
        }
    }

    pub(crate) fn show_decoding(&mut self, cx: &mut App, dictate: bool, finishing_load: bool) {
        self.listening = None;
        if !self.hud_enabled() {
            return;
        }
        let Some(origin) = self.hud_origin(cx) else {
            return;
        };
        let state = UiHud::Decoding {
            mode: if dictate {
                UiMode::Dictate
            } else {
                UiMode::Command
            },
            finishing_load,
        };
        self.replace_hud(cx, state, origin, true);
    }

    pub(crate) fn show_ephemeral(&mut self, cx: &mut App, state: UiHud, tag: &str) {
        self.log(&format!("hud: {tag}"));
        if !self.hud_enabled() {
            return;
        }
        // A hold in progress is never replaced by an error line (§3.2).
        if self.listening.is_some() {
            self.hud_queue.push_back(state);
            return;
        }
        if let Some(hud) = &self.hud {
            if hud.sticky {
                self.hud_queue.push_back(state);
                return;
            }
        }
        let Some(origin) = self.hud_origin(cx) else {
            return;
        };
        let dismiss = render_model(&state, &self.hud_keys()).dismiss_after_ms;
        if let Some(hud) = self.hud.take() {
            close_hud_window(hud.handle, cx);
        }
        match self.open_hud_window(cx, state, origin) {
            Ok(handle) => {
                self.hud = Some(HudWindow {
                    handle,
                    dismiss_at: dismiss.map(|ms| Instant::now() + Duration::from_millis(ms)),
                    sticky: false,
                });
            }
            Err(e) => self.log(&format!("hud open failed: {e:#}")),
        }
    }

    /// Open a HUD window for `state` at `origin` (see [`open_hud`]).
    fn open_hud_window(
        &self,
        cx: &mut App,
        state: UiHud,
        origin: (f64, f64),
    ) -> anyhow::Result<AnyWindowHandle> {
        let cursor = self.settings.hud == settings::Hud::Cursor;
        open_hud(
            cx,
            state,
            origin,
            self.hud_keys(),
            self.hud_intent_callback(),
            cursor,
        )
    }

    pub(crate) fn hide_hud(&mut self, cx: &mut App) {
        self.listening = None;
        if let Some(hud) = self.hud.take() {
            close_hud_window(hud.handle, cx);
            self.log("hud hidden");
        }
        self.drain_hud_queue(cx);
    }

    pub(crate) fn drain_hud_queue(&mut self, cx: &mut App) {
        if self.hud.is_some() || !self.hud_enabled() {
            return;
        }
        if let Some(state) = self.hud_queue.pop_front() {
            let dismiss = render_model(&state, &self.hud_keys()).dismiss_after_ms;
            if let Some(origin) = self.hud_origin(cx) {
                match self.open_hud_window(cx, state, origin) {
                    Ok(handle) => {
                        self.hud = Some(HudWindow {
                            handle,
                            dismiss_at: dismiss
                                .map(|ms| Instant::now() + Duration::from_millis(ms)),
                            sticky: false,
                        });
                    }
                    Err(e) => self.log(&format!("hud open failed: {e:#}")),
                }
            }
        }
    }

    pub(crate) fn refresh_hud_level(&mut self, cx: &mut App) {
        if self.hud.is_none() {
            if self.listening.is_none() {
                self.drain_hud_queue(cx);
            }
            return;
        }
        let expired = self
            .hud
            .as_ref()
            .and_then(|hud| hud.dismiss_at)
            .map(|t| Instant::now() >= t)
            .unwrap_or(false);
        if expired {
            if let Some(hud) = self.hud.take() {
                close_hud_window(hud.handle, cx);
            }
            self.drain_hud_queue(cx);
            return;
        }
        if !self.hud.as_ref().map(|hud| hud.sticky).unwrap_or(false) {
            return;
        }
        let level = if self.debug_wav.is_some() && self.mic_open {
            0.5
        } else {
            self.level
        };
        self.level = 0.0;
        self.sample_level_history(level);
        let mut dirty = false;
        if let Some(listening) = &mut self.listening {
            if (listening.level - level).abs() > 0.02 {
                listening.level = level;
                dirty = true;
            }
        }
        if dirty {
            self.refresh_hud_now(cx);
        }
    }

    /// Keep the last `LEVEL_HISTORY` levels for the waveform, one sample per
    /// `LEVEL_HISTORY_MS`, oldest dropped first.
    fn sample_level_history(&mut self, level: f32) {
        if self.listening.is_none() {
            return;
        }
        if self.level_history_at.elapsed().as_millis() < u128::from(LEVEL_HISTORY_MS) {
            return;
        }
        self.level_history_at = Instant::now();
        if self.level_history.len() == LEVEL_HISTORY {
            self.level_history.pop_front();
        }
        self.level_history.push_back(level);
    }

    /// Push the current listening state to the open HUD window (partial
    /// arrivals call this; the level tick calls it when dirty).
    pub(crate) fn refresh_hud_now(&mut self, cx: &mut App) {
        if let (Some(hud), Some(state)) = (&self.hud, self.listening_state()) {
            if hud.sticky {
                let handle = hud.handle;
                if let Err(e) = update_hud_window(handle, state, cx) {
                    self.log(&format!("hud update failed: {e:#}"));
                }
            }
        }
    }
}
