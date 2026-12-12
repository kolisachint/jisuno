//! Hosting the HUD island in its own window (macOS). Linux hosts it in a
//! layer-shell surface instead (`hud_layer`).
//!
//! The HUD window is a GPUI [`WindowKind::PopUp`]: on macOS that maps to a
//! non-activating `NSPanel` at the pop-up level (above normal windows, never
//! key), always on top, never stealing focus. It joins all Spaces and follows
//! the active one (`CanJoinAllSpaces | FullScreenAuxiliary` in gpui-pre-macos).
//!
//! gpui-pre-macos opens every window, `titlebar: None` included, with the
//! `Titled` style, so AppKit draws its window frame (rounded corners, a hairline
//! rim) and a drop shadow around the whole window rectangle, and the window
//! background is not fully clear (alpha 0.0001, for that shadow). Around a
//! small pill in a mostly transparent window this shows as a see-through box
//! behind the pill. [`open_hud_window`] makes the panel `Borderless` with no
//! shadow (`strip_window_frame`); the pill draws its own shadow and glow,
//! so only the `app-ui.md` §3 island shows.
//!
//! The app opens one window per HUD session via [`open_hud_window`], changes
//! its state in place, moves it with [`place_hud_window`], and closes it via
//! `close_hud_window`; the window's size follows its layout (see
//! [`HudLayout::window_size`]) with transparent margins around the island,
//! since the island height varies with the transcript and notes.
//!
//! Mouse input: the window ignores the mouse except while the pointer is over
//! the pill ([`sync_hud_mouse`], called from the app tick), so the margins
//! never take clicks meant for the app underneath, while the hands-free
//! buttons and the transcript's scrolling work.

use gpui::{
    point, prelude::*, px, size, AnyWindowHandle, App, Bounds, Point, Window, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};
use objc2_app_kit::NSView;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::hud_model::{HudState, KeyLabels};
use crate::hud_view::{HudLayout, HudView, IntentCallback};
use crate::tokens::{HUD_WINDOW_H, HUD_WINDOW_W};

/// Default HUD window size in points ([`HudLayout::window_size`] of the
/// default layout): the pill's max width plus room for the glow, and the row
/// plus the transcript. The pill draws at the top (or bottom, above the
/// caret), centred; transparent margins show the desktop through.
pub const HUD_WINDOW_SIZE: (f32, f32) = (HUD_WINDOW_W, HUD_WINDOW_H);

/// Open the HUD window at `origin` (GPUI global points, e.g. from
/// `jisuno_platform::hud_placement::hud_origin`) showing `state`. `keys`
/// feeds the key hints; `on_intent` receives the pause/resume and stop presses.
pub fn open_hud_window(
    cx: &mut App,
    state: HudState,
    origin: (f64, f64),
    layout: HudLayout,
    keys: KeyLabels,
    on_intent: Option<IntentCallback>,
) -> anyhow::Result<WindowHandle<HudView>> {
    let (w, h) = layout.window_size();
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
            // No titlebar: with `Some`, gpui-pre-macos adds the Closable
            // mask (traffic lights). `None` still opens a Titled window,
            // whose frame and shadow `strip_window_frame` removes.
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            window_background: gpui::WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |window, cx| {
            strip_window_frame(window);
            set_click_through(window);
            cx.new(|_| HudView::new(state, keys, on_intent).with_layout(layout))
        },
    )
}

/// Move the open HUD window to `origin` (GPUI global points) and lay it out
/// for `layout`, resizing it to [`HudLayout::window_size`]: a new session
/// that takes over a window still showing the last result follows the caret
/// instead of staying where the last one was. A closed window is a no-op.
pub fn place_hud_window(
    handle: AnyWindowHandle,
    origin: (f64, f64),
    layout: HudLayout,
    cx: &mut App,
) {
    let Some(typed) = handle.downcast::<HudView>() else {
        return;
    };
    let _ = typed.update(cx, |view, window, cx| {
        view.set_layout(layout, cx);
        let Some(ns_window) = ns_window_of(window) else {
            return;
        };
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        let Some(primary) = objc2_app_kit::NSScreen::screens(mtm).firstObject() else {
            return;
        };
        // AppKit frames are bottom-left based on the primary screen; GPUI
        // global points are top-left based on the same screen.
        let (w, h) = layout.window_size();
        let (w, h) = (f64::from(w), f64::from(h));
        let primary_h = primary.frame().size.height;
        let frame = objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(origin.0, primary_h - origin.1 - h),
            objc2_foundation::NSSize::new(w, h),
        );
        ns_window.setFrame_display(frame, true);
    });
}

/// The style mask of the HUD panel: no frame, and still a non-activating
/// panel (a click on the pill never activates the app).
fn hud_style_mask() -> objc2_app_kit::NSWindowStyleMask {
    objc2_app_kit::NSWindowStyleMask::Borderless
        | objc2_app_kit::NSWindowStyleMask::NonactivatingPanel
}

/// Remove the system window frame and shadow from the HUD panel, so the
/// transparent margins around the pill show nothing (no ghost box). Changing
/// the style mask keeps the content view (gpui-pre-macos does the same for
/// simple full screen); the panel never becomes key, so the key status that a
/// style change resigns is not lost.
fn strip_window_frame(window: &Window) {
    if let Some(ns_window) = ns_window_of(window) {
        let mask = hud_style_mask();
        if ns_window.styleMask() != mask {
            ns_window.setStyleMask(mask);
        }
        ns_window.setHasShadow(false);
    }
}

/// Start the HUD window click-through (`NSWindow.ignoresMouseEvents`):
/// the transparent margins never take clicks meant for the menu bar or the
/// app underneath. [`sync_hud_mouse`] lets the pill itself take the mouse
/// while the pointer is over it.
fn set_click_through(window: &Window) {
    if let Some(ns_window) = ns_window_of(window) {
        ns_window.setIgnoresMouseEvents(true);
    }
}

/// The window's `NSWindow`, through GPUI's AppKit content view.
fn ns_window_of(window: &Window) -> Option<objc2::rc::Retained<objc2_app_kit::NSWindow>> {
    let handle = HasWindowHandle::window_handle(window).ok()?;
    if let RawWindowHandle::AppKit(appkit) = handle.as_raw() {
        // SAFETY: GPUI's AppKit handle is this window's content NSView, which
        // stays alive while the window is open (we hold the window here).
        let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
        return view.window();
    }
    None
}

/// Let the HUD take the mouse only while the pointer is over the pill:
/// `ignoresMouseEvents` off inside the pill's painted bounds, on everywhere
/// else. Polled from the app tick (a click-through window gets no mouse-moved
/// events of its own). A closed window is a no-op.
pub fn sync_hud_mouse(handle: AnyWindowHandle, cx: &mut App) {
    let Some(typed) = handle.downcast::<HudView>() else {
        return;
    };
    let _ = typed.update(cx, |view, window, _| {
        let Some(ns_window) = ns_window_of(window) else {
            return;
        };
        let inside = view.pill_bounds().is_some_and(|bounds| {
            // Screen points, bottom-left origin, for both the pointer and the
            // frame; the pill bounds are window points from the top-left.
            let mouse = objc2_app_kit::NSEvent::mouseLocation();
            let frame = ns_window.frame();
            let x = mouse.x - frame.origin.x;
            let y = frame.origin.y + frame.size.height - mouse.y;
            x.is_finite() && y.is_finite() && bounds.contains(&point(px(x as f32), px(y as f32)))
        });
        if ns_window.ignoresMouseEvents() == inside {
            ns_window.setIgnoresMouseEvents(!inside);
        }
    });
}
