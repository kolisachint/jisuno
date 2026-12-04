//! Hosting the HUD island in its own window (macOS only).
//!
//! The HUD window is a GPUI [`WindowKind::PopUp`]: on macOS that maps to a
//! non-activating `NSPanel` at the pop-up level (above normal windows, never
//! key), which is exactly the `app-ui.md` §3 island: borderless (transparent
//! titlebar, full-size content view, transparent background), always on top,
//! never stealing focus. It joins all Spaces and follows the active one
//! (`CanJoinAllSpaces | FullScreenAuxiliary` in gpui-pre-macos).
//!
//! The app opens one window per HUD state via [`open_hud_window`] and closes
//! it via [`close_hud_window`]; the window is fixed-size (see
//! [`HUD_WINDOW_SIZE`]) with transparent margins around the island, since the
//! island height varies with partial text and notes.

use gpui::{
    prelude::*, px, size, AnyWindowHandle, App, Bounds, Point, Window, WindowBounds, WindowHandle,
    WindowKind, WindowOptions,
};
use objc2_app_kit::NSView;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::hud_view::{HudView, IntentCallback};
use crate::{
    hud_model::{HudState, KeyLabels},
    tokens::{HUD_WINDOW_H, HUD_WINDOW_W},
};

/// Fixed HUD window size in points: the pill's max width plus room for the
/// glow, and the row plus two lines of live text. The pill draws at the top,
/// centred; transparent margins show the desktop through.
pub const HUD_WINDOW_SIZE: (f32, f32) = (HUD_WINDOW_W, HUD_WINDOW_H);

/// Open the HUD window at `origin` (GPUI global points, e.g. from
/// `jisuno_platform::hud_placement::hud_origin`) showing `state`. `keys`
/// feeds the key hints; `on_intent` receives the pause/resume and stop presses.
pub fn open_hud_window(
    cx: &mut App,
    state: HudState,
    origin: (f64, f64),
    keys: KeyLabels,
    on_intent: Option<IntentCallback>,
) -> anyhow::Result<WindowHandle<HudView>> {
    let (w, h) = HUD_WINDOW_SIZE;
    let bounds = Bounds {
        origin: Point {
            x: px(origin.0 as f32),
            y: px(origin.1 as f32),
        },
        size: size(px(w), px(h)),
    };
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            // No titlebar at all: with `Some`, gpui-pre-macos adds the
            // Closable mask (traffic lights) and `None` position restores
            // the default buttons. Bare Titled|FullSizeContentView draws
            // nothing, which is the borderless HUD island.
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| {
            set_click_through(window);
            cx.new(|_| HudView::new(state, keys, on_intent))
        },
    )
}

/// Make the whole HUD window click-through (`NSWindow.ignoresMouseEvents`):
/// the transparent margins and the island never take clicks meant for the
/// menu bar or the app underneath. Set on every open, since each HUD state
/// is a new window.
fn set_click_through(window: &Window) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        // SAFETY: GPUI's AppKit handle is this window's content NSView, which
        // stays alive while the window is open (the callback runs during open).
        let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
        if let Some(ns_window) = view.window() {
            ns_window.setIgnoresMouseEvents(true);
        }
    }
}

/// Update the showing HUD window's state, if it is still open.
pub fn update_hud_window(
    handle: AnyWindowHandle,
    state: HudState,
    cx: &mut App,
) -> anyhow::Result<()> {
    let handle: WindowHandle<HudView> = handle
        .downcast()
        .ok_or_else(|| anyhow::anyhow!("HUD window changed type"))?;
    handle.update(cx, |view, _, cx| {
        view.set_state(state, cx);
    })?;
    Ok(())
}

/// Close the HUD window, if it is still open.
pub fn close_hud_window(handle: AnyWindowHandle, cx: &mut App) {
    if let Some(typed) = handle.downcast::<HudView>() {
        let _ = typed.update(cx, |_, window, _| {
            window.remove_window();
        });
    }
}
