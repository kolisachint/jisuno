//! Hosting the HUD and the popover as Wayland layer-shell surfaces (Linux,
//! Hyprland). The macOS equivalents are `hud_window` (NSPanel) and the
//! status-item popover; on Linux both are GPUI `WindowKind::LayerShell`
//! surfaces with a transparent background (no opaque region, no blur, no
//! compositor frame), so the pill floats over the desktop.
//!
//! A Wayland surface takes input over its whole area unless it sets an input
//! region, transparent pixels included, so the HUD's empty margins would
//! swallow clicks meant for the windows underneath: an invisible box around
//! the pill. [`sync_hud_input_region`] (called from the app tick) limits the
//! HUD's input region to the pill's painted bounds.
//!
//! HUD: namespace `jisuno-hud`, overlay layer, no keyboard focus. Top-centre
//! mode anchors `TOP` only (the compositor centres it on the output); cursor
//! mode anchors `TOP | LEFT` with margins at the cursor. Popover: namespace
//! `jisuno-popover`, anchored `TOP | RIGHT` under the bar, on-demand keyboard
//! focus so Esc closes it.

use gpui::{
    layer_shell::{Anchor, KeyboardInteractivity, Layer, LayerShellOptions},
    prelude::*,
    px, size, AnyWindowHandle, App, Bounds, Point, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowKind, WindowOptions,
};

use crate::hud_model::{HudState, KeyLabels};
use crate::hud_view::{HudView, IntentCallback};
use crate::tokens::{HUD_WINDOW_H, HUD_WINDOW_W};

/// Where the HUD surface sits on the output.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LayerPlacement {
    /// Centred horizontally, `HUD_TOP_MARGIN` below the top edge.
    TopCentre,
    /// `left` and `top` in points from the output's top-left corner (cursor mode).
    At { left: f32, top: f32 },
}

/// Gap between the top edge and the top-centre HUD, in points.
pub const HUD_TOP_MARGIN: f32 = 8.0;

/// Layer-shell options for the HUD: overlay layer, no keyboard, no exclusive
/// zone, so windows keep their full area.
pub fn hud_layer_options(placement: LayerPlacement) -> LayerShellOptions {
    let (anchor, margin) = match placement {
        LayerPlacement::TopCentre => (Anchor::TOP, (HUD_TOP_MARGIN, 0.0, 0.0, 0.0)),
        LayerPlacement::At { left, top } => (Anchor::TOP | Anchor::LEFT, (top, 0.0, 0.0, left)),
    };
    LayerShellOptions {
        namespace: "jisuno-hud".to_string(),
        layer: Layer::Overlay,
        anchor,
        exclusive_zone: Some(px(0.0)),
        exclusive_edge: None,
        margin: Some((px(margin.0), px(margin.1), px(margin.2), px(margin.3))),
        keyboard_interactivity: KeyboardInteractivity::None,
    }
}

/// Layer-shell options for the popover (`TOP | RIGHT`, on-demand keyboard so
/// Esc reaches it). `top` is the gap under the bar; `right` the gap from the
/// right edge.
pub fn popover_layer_options(top: f32, right: f32) -> LayerShellOptions {
    LayerShellOptions {
        namespace: "jisuno-popover".to_string(),
        layer: Layer::Overlay,
        anchor: Anchor::TOP | Anchor::RIGHT,
        exclusive_zone: Some(px(0.0)),
        exclusive_edge: None,
        margin: Some((px(top), px(right), px(0.0), px(0.0))),
        keyboard_interactivity: KeyboardInteractivity::OnDemand,
    }
}

/// Window options for a transparent layer-shell surface of `width` x `height`.
pub fn layer_window_options(layer: LayerShellOptions, width: f32, height: f32) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds {
            origin: Point::default(),
            size: size(px(width), px(height)),
        })),
        titlebar: None,
        focus: false,
        show: true,
        kind: WindowKind::LayerShell(layer),
        is_movable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some("jisuno".to_string()),
        ..Default::default()
    }
}

/// Open the HUD as a layer-shell surface showing `state`.
pub fn open_hud_layer(
    cx: &mut App,
    state: HudState,
    placement: LayerPlacement,
    keys: KeyLabels,
    on_intent: Option<IntentCallback>,
) -> anyhow::Result<WindowHandle<HudView>> {
    let options = layer_window_options(hud_layer_options(placement), HUD_WINDOW_W, HUD_WINDOW_H);
    cx.open_window(options, |_, cx| {
        cx.new(|_| HudView::new(state, keys, on_intent))
    })
}

/// Limit the HUD surface's input region to the pill's painted bounds, so the
/// transparent margins pass clicks through to the windows underneath. Before
/// the first paint the whole surface keeps the default region. The region is
/// sent only when the pill's bounds change (each change commits the
/// surface). A closed window is a no-op.
pub fn sync_hud_input_region(handle: AnyWindowHandle, cx: &mut App) {
    let Some(typed) = handle.downcast::<HudView>() else {
        return;
    };
    let _ = typed.update(cx, |view, window, _| {
        if let Some(bounds) = view.take_input_region_change() {
            window.set_input_region(Some(&[bounds]));
        }
    });
}
