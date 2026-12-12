//! HUD windows: listening/decoding/ephemeral show, hide, level refresh.
//!
//! One HUD window per session: a new state replaces the old one in place
//! ([`AppState::present_hud`]). Closing one window and opening the next made
//! macOS fade the old panel out while the new one faded in, so two pills
//! showed at once on every state change.

use std::time::{Duration, Instant};

use std::rc::Rc;

use gpui::{AnyWindowHandle, App};
use jisuno_logic::keybindings::Platform;
use jisuno_logic::settings;
use jisuno_platform::hud_placement::{
    caret_placement, hud_origin, menu_bar_height, mouse_position_gpui, Display, HudSize, Screen,
};
#[cfg(target_os = "linux")]
use jisuno_ui::hud_layer::{open_hud_layer, sync_hud_input_region, LayerPlacement};
use jisuno_ui::hud_model::{
    render_model, HudIntent as UiIntent, HudState as UiHud, KeyLabels, Mode as UiMode,
};
use jisuno_ui::hud_view::{
    close_hud_window, present_in_hud_window, update_hud_window, HudLayout, IntentCallback,
};
#[cfg(target_os = "macos")]
use jisuno_ui::hud_window::{open_hud_window, place_hud_window, sync_hud_mouse};

use super::state::{AppState, HudPlace, HudWindow, LEVEL_HISTORY, LEVEL_HISTORY_MS};

/// Open the HUD for `state`, returning its window. macOS: the NSPanel at
/// the place's origin, sized for its layout. Linux: a layer-shell surface,
/// top-centre, or at the origin when the place is a free point (the mouse).
fn open_hud(
    cx: &mut App,
    state: UiHud,
    place: HudPlace,
    keys: KeyLabels,
    on_intent: IntentCallback,
) -> anyhow::Result<AnyWindowHandle> {
    #[cfg(target_os = "macos")]
    {
        open_hud_window(cx, state, place.origin, place.layout, keys, Some(on_intent))
            .map(Into::into)
    }
    #[cfg(target_os = "linux")]
    {
        let placement = if place.free {
            LayerPlacement::At {
                left: place.origin.0 as f32,
                top: place.origin.1 as f32,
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

    /// The HUD layout for a display `width` points wide: macOS widens the
    /// transcript column with the display; the Linux layer surface keeps the
    /// default size.
    fn screen_layout(width: f64) -> HudLayout {
        #[cfg(target_os = "macos")]
        {
            HudLayout {
                text_w: jisuno_platform::hud_placement::hud_text_width(width) as f32,
                anchor_bottom: false,
            }
        }
        #[cfg(not(target_os = "macos"))]
        {
            let _ = width;
            HudLayout::default()
        }
    }

    fn layout_size(layout: HudLayout) -> HudSize {
        let (width, height) = layout.window_size();
        HudSize {
            width: f64::from(width),
            height: f64::from(height),
        }
    }

    /// The display that holds the global point `(x, y)`, with the strip at
    /// its top the HUD must clear; the primary display when none does.
    fn display_at(cx: &App, x: f64, y: f64) -> Display {
        let primary = cx.primary_display().map(|display| display.id());
        for display in cx.displays() {
            let bounds = display.bounds();
            let visible = display.visible_bounds();
            let mut found = Display {
                x: bounds.origin.x.to_f64(),
                y: bounds.origin.y.to_f64(),
                width: bounds.size.width.to_f64(),
                height: bounds.size.height.to_f64(),
                top_reserved: (visible.origin.y - bounds.origin.y).to_f64().max(0.0),
            };
            if found.contains(x, y) {
                if Some(display.id()) == primary {
                    found.top_reserved = found.top_reserved.max(menu_bar_height());
                }
                return found;
            }
        }
        let screen = Self::display_metrics(cx);
        Display {
            x: 0.0,
            y: 0.0,
            width: screen.width,
            height: screen.height,
            top_reserved: screen.usable_top,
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
        let Some(state) = self.listening_state() else {
            return;
        };
        let Some(origin) = self.fresh_hud_place(cx) else {
            return;
        };
        // A new session follows the caret (or mouse), even when it takes
        // over a window still showing the last result.
        #[cfg(target_os = "macos")]
        if let Some(hud) = self.hud.as_mut() {
            if hud.place != origin {
                place_hud_window(hud.handle, origin.origin, origin.layout, cx);
                hud.place = origin;
            }
        }
        self.replace_hud(cx, state, origin, true);
    }

    /// Where the HUD goes: the open window's place while one is open (a
    /// state change never moves it), else a fresh one ([`Self::fresh_hud_place`]).
    pub(crate) fn hud_origin(&self, cx: &App) -> Option<HudPlace> {
        if let Some(hud) = &self.hud {
            return Some(hud.place);
        }
        self.fresh_hud_place(cx)
    }

    /// Where a new HUD window goes for the `hud` setting: beside the text
    /// caret for `caret` (at the notch when the app reports none), at the
    /// notch, or below the mouse. `None` for `off`, or `cursor` with the
    /// pointer unknown. The caret query is bounded by a short Accessibility
    /// timeout.
    pub(crate) fn fresh_hud_place(&self, cx: &App) -> Option<HudPlace> {
        let hud = self.settings.hud;
        if hud == settings::Hud::Off {
            return None;
        }
        if hud == settings::Hud::Caret {
            if let Some(caret) = jisuno_platform::caret::caret_rect() {
                let display = Self::display_at(cx, caret.x, caret.y);
                let layout = Self::screen_layout(display.width);
                let placed = caret_placement(caret, display, Self::layout_size(layout));
                return Some(HudPlace {
                    origin: placed.origin,
                    layout: HudLayout {
                        anchor_bottom: placed.above,
                        ..layout
                    },
                    free: true,
                });
            }
        }
        let screen = Self::display_metrics(cx);
        let layout = Self::screen_layout(screen.width);
        let mouse = if hud == settings::Hud::Cursor {
            mouse_position_gpui(screen.height)
        } else {
            None
        };
        hud_origin(hud, screen, Self::layout_size(layout), mouse).map(|origin| HudPlace {
            origin,
            layout,
            free: hud == settings::Hud::Cursor,
        })
    }

    pub(crate) fn replace_hud(
        &mut self,
        cx: &mut App,
        state: UiHud,
        origin: HudPlace,
        sticky: bool,
    ) {
        self.present_hud(cx, state, origin, sticky, None);
    }

    /// Show `state` in the HUD: in the open window when there is one (it
    /// stays where it is), else in a new window at `origin`.
    fn present_hud(
        &mut self,
        cx: &mut App,
        state: UiHud,
        origin: HudPlace,
        sticky: bool,
        dismiss_at: Option<Instant>,
    ) {
        if let Some(hud) = self.hud.as_ref() {
            let handle = hud.handle;
            match present_in_hud_window(handle, state.clone(), self.hud_keys(), cx) {
                Ok(()) => {
                    if let Some(hud) = self.hud.as_mut() {
                        hud.sticky = sticky;
                        hud.dismiss_at = dismiss_at;
                    }
                    return;
                }
                Err(e) => {
                    // Closed under us (or replaced): open a fresh one.
                    self.log(&format!("hud update failed, reopening: {e:#}"));
                    close_hud_window(handle, cx);
                    self.hud = None;
                }
            }
        }
        match self.open_hud_window(cx, state, origin) {
            Ok(handle) => {
                self.hud = Some(HudWindow {
                    handle,
                    dismiss_at,
                    sticky,
                    place: origin,
                });
                self.log(&format!(
                    "hud open ({}, {}){}",
                    origin.origin.0 as i64,
                    origin.origin.1 as i64,
                    if origin.layout.anchor_bottom {
                        " above the caret"
                    } else {
                        ""
                    }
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
        let dismiss_at = dismiss.map(|ms| Instant::now() + Duration::from_millis(ms));
        self.present_hud(cx, state, origin, false, dismiss_at);
    }

    /// Open a HUD window for `state` at `origin` (see [`open_hud`]).
    fn open_hud_window(
        &self,
        cx: &mut App,
        state: UiHud,
        origin: HudPlace,
    ) -> anyhow::Result<AnyWindowHandle> {
        open_hud(
            cx,
            state,
            origin,
            self.hud_keys(),
            self.hud_intent_callback(),
        )
    }

    /// End the HUD's current state. The window is not closed here: a queued
    /// state, or the state the caller shows next in this tick, takes it over
    /// in place; with nothing to show, the tick closes it
    /// (`refresh_hud_level`), so a hide followed by a show never stacks two
    /// pills.
    pub(crate) fn hide_hud(&mut self, cx: &mut App) {
        self.listening = None;
        if let Some(hud) = self.hud.as_mut() {
            hud.sticky = false;
            hud.dismiss_at = Some(Instant::now());
            self.log("hud hidden");
        }
        self.drain_hud_queue(cx);
    }

    /// The HUD is free for the next queued state: no window, or a window
    /// whose state has ended (not sticky, dismiss time passed).
    fn hud_free(&self) -> bool {
        match &self.hud {
            None => true,
            Some(hud) => !hud.sticky && hud.dismiss_at.is_some_and(|t| Instant::now() >= t),
        }
    }

    pub(crate) fn drain_hud_queue(&mut self, cx: &mut App) {
        if !self.hud_free() || !self.hud_enabled() {
            return;
        }
        if let Some(state) = self.hud_queue.pop_front() {
            let dismiss = render_model(&state, &self.hud_keys()).dismiss_after_ms;
            let dismiss_at = dismiss.map(|ms| Instant::now() + Duration::from_millis(ms));
            if let Some(origin) = self.hud_origin(cx) {
                self.present_hud(cx, state, origin, false, dismiss_at);
            }
        }
    }

    pub(crate) fn refresh_hud_level(&mut self, cx: &mut App) {
        // macOS: the pill takes the mouse only while the pointer is over it.
        #[cfg(target_os = "macos")]
        if let Some(hud) = &self.hud {
            sync_hud_mouse(hud.handle, cx);
        }
        // Linux: the layer surface takes input only over the pill.
        #[cfg(target_os = "linux")]
        if let Some(hud) = &self.hud {
            sync_hud_input_region(hud.handle, cx);
        }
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
            // The next queued state takes the window over in place; with
            // none, the window closes.
            if self.listening.is_none() && !self.hud_queue.is_empty() {
                self.drain_hud_queue(cx);
                return;
            }
            if let Some(hud) = self.hud.take() {
                close_hud_window(hud.handle, cx);
            }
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
