//! HUD window placement: where the island goes for each `hud` setting.
//!
//! `app-ui.md` §3.1: `notch` hangs from the bottom edge of the notch (top
//! center, under the menu bar; on a Mac without a notch, under the menu bar,
//! centred); `cursor` sits 24 px below the mouse pointer, centred;
//! `off` draws nothing. All coordinates here are GPUI global points:
//! origin at the top-left of the primary display, y grows downward — the
//! same space as `PlatformDisplay::bounds()`, so the app can pass the result
//! straight into `WindowBounds::Windowed`.
//!
//! Linux (Hyprland): the focused monitor's logical size and reserved edges
//! come from `hyprctl monitors -j`, and the pointer from `hyprctl cursorpos`.
//! Positions for the HUD are relative to that monitor's top-left corner.
//!
//! Pure: unit-tested on all OSes. The mouse query is macOS and Linux only.

/// A display's size in points, from `PlatformDisplay::bounds().size`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Screen {
    /// Full display size, including the menu bar area.
    pub width: f64,
    /// Full display size, including the menu bar area.
    pub height: f64,
    /// Top of the usable area (below the menu bar), in the same space as
    /// `PlatformDisplay::visible_bounds().origin.y`. Not used for the HUD:
    /// it is 0 while the menu bar auto-hides.
    pub usable_top: f64,
    /// Bottom of the menu bar strip the notch and under-menu-bar HUD hang
    /// from: see [`menu_bar_height`].
    pub menu_bar_h: f64,
}

/// The HUD window size in points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HudSize {
    pub width: f64,
    pub height: f64,
}

/// Gap between the mouse pointer and the top of the cursor HUD (§3.1).
pub const CURSOR_GAP: f64 = 24.0;

/// Height of the menu bar strip on the primary screen (the one that owns the
/// menu bar), from `safeAreaInsets.top` on a notched screen and the menu bar
/// thickness otherwise. `0.0` when unknown. Call from the main thread.
///
/// The thickness, not `visibleFrame`, is used on purpose: `visibleFrame` spans
/// the full screen while the menu bar auto-hides, which would put the HUD over
/// the menu bar when it slides in.
pub fn menu_bar_height() -> f64 {
    #[cfg(target_os = "linux")]
    {
        // The top reserved edge is the bar (waybar) on the focused monitor.
        focused_screen().map_or(0.0, |screen| screen.menu_bar_h)
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSScreen, NSStatusBar};
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return 0.0;
        };
        let safe_top = NSScreen::screens(mtm)
            .firstObject()
            .map_or(0.0, |screen| screen.safeAreaInsets().top);
        menu_bar_height_for(safe_top, NSStatusBar::systemStatusBar().thickness())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        0.0
    }
}

/// The focused monitor as a [`Screen`] in logical pixels. The top reserved
/// edge (a bar) is both `usable_top` and `menu_bar_h`. `None` off Linux or
/// when Hyprland cannot be queried.
pub fn focused_screen() -> Option<Screen> {
    #[cfg(target_os = "linux")]
    {
        let monitors = crate::hyprctl::monitors().ok()?;
        let monitor = crate::hyprctl::focused_monitor(&monitors)?;
        let top = monitor.reserved[1].max(0.0);
        Some(Screen {
            width: monitor.width,
            height: monitor.height,
            usable_top: top,
            menu_bar_h: top,
        })
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

/// Pure rule behind [`menu_bar_height`]: a notched screen (`safe_top > 0`)
/// uses its safe-area inset, any other screen the menu bar thickness.
pub fn menu_bar_height_for(safe_top: f64, status_thickness: f64) -> f64 {
    if safe_top > 0.0 {
        safe_top
    } else {
        status_thickness.max(0.0)
    }
}

/// Top-left origin for the HUD window, or `None` for `hud: off` (and when
/// `hud: cursor` but the pointer position is unknown).
pub fn hud_origin(
    hud: jisuno_logic::settings::Hud,
    screen: Screen,
    hud_size: HudSize,
    mouse: Option<(f64, f64)>,
) -> Option<(f64, f64)> {
    use jisuno_logic::settings::Hud;
    match hud {
        Hud::Off => None,
        // Hangs from the bottom of the notch, or of the menu bar on a Mac
        // without one (`menu_bar_h` covers both).
        // `caret` falls back here when the app reports no caret
        // ([`caret_placement`] places it when one is known).
        Hud::Notch | Hud::Caret => Some((
            ((screen.width - hud_size.width) / 2.0).max(0.0),
            screen.menu_bar_h.max(0.0),
        )),
        Hud::Cursor => {
            let (mx, my) = mouse?;
            let x =
                (mx - hud_size.width / 2.0).clamp(0.0, (screen.width - hud_size.width).max(0.0));
            let y = (my + CURSOR_GAP).clamp(0.0, (screen.height - hud_size.height).max(0.0));
            Some((x, y))
        }
    }
}

/// Gap between the caret's line and the HUD's pill.
pub const CARET_GAP: f64 = 14.0;

/// Margin kept between the HUD window and a display's edges.
pub const SCREEN_MARGIN: f64 = 8.0;

/// A display's full rectangle in GPUI global points, with the strip at its
/// top (menu bar, notch) that the HUD must not cover.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Display {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub top_reserved: f64,
}

impl Display {
    /// Whether the global point `(x, y)` is on this display.
    pub fn contains(&self, x: f64, y: f64) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// Where the caret HUD goes: the window origin, and whether it sits above
/// the caret's line (the pill then hugs the window's bottom edge, nearest
/// the line).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CaretPlacement {
    pub origin: (f64, f64),
    pub above: bool,
}

/// Place the HUD beside the caret so it never covers the line being typed:
/// below the line when the window fits there, else above it, else on the
/// side with more room. Horizontally centred on the caret and kept inside
/// `display` (and below its top strip).
pub fn caret_placement(
    caret: crate::caret::Rect,
    display: Display,
    hud_size: HudSize,
) -> CaretPlacement {
    let top = display.y + display.top_reserved.max(0.0);
    let bottom = display.y + display.height - SCREEN_MARGIN;
    let line_top = caret.y;
    let line_bottom = caret.y + caret.height;
    let room_below = bottom - (line_bottom + CARET_GAP);
    let room_above = (line_top - CARET_GAP) - top;
    let above = room_below < hud_size.height && room_above > room_below;
    let y = if above {
        line_top - CARET_GAP - hud_size.height
    } else {
        line_bottom + CARET_GAP
    };
    let y = y.clamp(top, (bottom - hud_size.height).max(top));
    let left = display.x + SCREEN_MARGIN;
    let right = display.x + display.width - SCREEN_MARGIN;
    let x = (caret.x - hud_size.width / 2.0).clamp(left, (right - hud_size.width).max(left));
    CaretPlacement {
        origin: (x, y),
        above,
    }
}

/// Width of the HUD's transcript column for a display `display_width`
/// points wide: half the display, between [`HUD_TEXT_MIN`] and
/// [`HUD_TEXT_MAX`], so a large display shows more words per line.
pub fn hud_text_width(display_width: f64) -> f64 {
    (display_width * 0.5)
        .clamp(HUD_TEXT_MIN, HUD_TEXT_MAX)
        .round()
}

/// Narrowest transcript column (small displays).
pub const HUD_TEXT_MIN: f64 = 420.0;
/// Widest transcript column (large displays).
pub const HUD_TEXT_MAX: f64 = 960.0;

/// The mouse pointer in GPUI global points (`None` when it cannot be read).
/// Converts the AppKit bottom-left global position into the top-left space
/// using the primary display height. Call from the main thread.
pub fn mouse_position_gpui(primary_height: f64) -> Option<(f64, f64)> {
    #[cfg(target_os = "linux")]
    {
        // Hyprland's cursor is global; the HUD space starts at the focused
        // monitor's top-left corner.
        let _ = primary_height;
        let (cx, cy) = crate::hyprctl::cursor_position().ok()?;
        let monitors = crate::hyprctl::monitors().ok()?;
        let monitor = crate::hyprctl::focused_monitor(&monitors)?;
        Some((cx - monitor.x, cy - monitor.y))
    }
    #[cfg(target_os = "macos")]
    {
        let point = objc2_app_kit::NSEvent::mouseLocation();
        if point.x.is_finite() && point.y.is_finite() {
            return Some((point.x, primary_height - point.y));
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = primary_height;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jisuno_logic::settings::Hud;

    fn screen() -> Screen {
        Screen {
            width: 1512.0,
            height: 982.0,
            usable_top: 0.0,
            menu_bar_h: 24.0,
        }
    }

    fn size() -> HudSize {
        HudSize {
            width: 560.0,
            height: 170.0,
        }
    }

    #[test]
    fn notch_is_top_center_under_the_menu_bar() {
        assert_eq!(
            hud_origin(Hud::Notch, screen(), size(), None),
            Some(((1512.0 - 560.0) / 2.0, 24.0))
        );
    }

    #[test]
    fn notch_hangs_from_the_notch_inset_on_a_notched_screen() {
        let notched = Screen {
            width: 1512.0,
            height: 982.0,
            usable_top: 38.0,
            menu_bar_h: menu_bar_height_for(38.0, 24.0),
        };
        assert_eq!(
            hud_origin(Hud::Notch, notched, size(), None),
            Some(((1512.0 - 560.0) / 2.0, 38.0))
        );
    }

    #[test]
    fn notch_is_under_the_menu_bar_without_a_notch_even_when_it_auto_hides() {
        // Auto-hidden menu bar: visible top is 0, the HUD still clears the strip.
        let auto_hidden = Screen {
            width: 1280.0,
            height: 800.0,
            usable_top: 0.0,
            menu_bar_h: menu_bar_height_for(0.0, 24.0),
        };
        assert_eq!(
            hud_origin(Hud::Notch, auto_hidden, size(), None),
            Some(((1280.0 - 560.0) / 2.0, 24.0))
        );
    }

    #[test]
    fn menu_bar_height_uses_the_inset_only_on_notched_screens() {
        assert_eq!(menu_bar_height_for(38.0, 24.0), 38.0);
        assert_eq!(menu_bar_height_for(0.0, 24.0), 24.0);
        assert_eq!(menu_bar_height_for(0.0, -1.0), 0.0);
    }

    #[test]
    fn cursor_is_24px_below_the_pointer_centred() {
        assert_eq!(
            hud_origin(Hud::Cursor, screen(), size(), Some((800.0, 400.0))),
            Some((800.0 - 280.0, 424.0))
        );
    }

    #[test]
    fn cursor_clamps_to_the_display() {
        // Bottom-right corner: clamped inside.
        assert_eq!(
            hud_origin(Hud::Cursor, screen(), size(), Some((1500.0, 970.0))),
            Some((1512.0 - 560.0, 982.0 - 170.0))
        );
        // Top-left corner: clamped at zero.
        assert_eq!(
            hud_origin(Hud::Cursor, screen(), size(), Some((10.0, 0.0))),
            Some((0.0, 24.0))
        );
    }

    #[test]
    fn off_and_unknown_mouse_draw_nothing() {
        assert_eq!(
            hud_origin(Hud::Off, screen(), size(), Some((1.0, 1.0))),
            None
        );
        assert_eq!(hud_origin(Hud::Cursor, screen(), size(), None), None);
    }

    fn display() -> Display {
        Display {
            x: 0.0,
            y: 0.0,
            width: 1512.0,
            height: 982.0,
            top_reserved: 38.0,
        }
    }

    fn caret(x: f64, y: f64) -> crate::caret::Rect {
        crate::caret::Rect {
            x,
            y,
            width: 0.0,
            height: 18.0,
        }
    }

    fn big() -> HudSize {
        HudSize {
            width: 836.0,
            height: 320.0,
        }
    }

    #[test]
    fn caret_hud_sits_below_the_line_when_it_fits() {
        let placed = caret_placement(caret(700.0, 200.0), display(), big());
        assert!(!placed.above);
        assert_eq!(placed.origin, (700.0 - 418.0, 200.0 + 18.0 + CARET_GAP));
    }

    #[test]
    fn caret_hud_goes_above_the_line_near_the_bottom() {
        let placed = caret_placement(caret(700.0, 800.0), display(), big());
        assert!(placed.above);
        // The window's bottom edge stops a gap above the caret's line.
        assert_eq!(placed.origin.1 + 320.0, 800.0 - CARET_GAP);
    }

    #[test]
    fn caret_hud_never_covers_the_line() {
        for y in [40.0, 120.0, 330.0, 480.0, 640.0, 900.0, 960.0] {
            let placed = caret_placement(caret(700.0, y), display(), big());
            let (top, bottom) = (placed.origin.1, placed.origin.1 + 320.0);
            let overlaps = top < y + 18.0 && bottom > y;
            assert!(!overlaps, "caret at {y}: hud {top}..{bottom}");
        }
    }

    #[test]
    fn caret_hud_stays_on_the_caret_display() {
        let right = Display {
            x: 1512.0,
            y: -200.0,
            width: 1920.0,
            height: 1080.0,
            top_reserved: 25.0,
        };
        let edge = caret_placement(caret(3420.0, 100.0), right, big());
        assert_eq!(edge.origin.0, 1512.0 + 1920.0 - SCREEN_MARGIN - 836.0);
        let start = caret_placement(caret(1515.0, -150.0), right, big());
        assert_eq!(start.origin.0, 1512.0 + SCREEN_MARGIN);
        assert!(right.contains(1600.0, 0.0));
        assert!(!display().contains(1600.0, 0.0));
    }

    #[test]
    fn caret_hud_clears_the_menu_bar() {
        // A caret just under the menu bar on a short display: above has no
        // room, so the HUD goes below and never under the top strip.
        let placed = caret_placement(caret(700.0, 45.0), display(), big());
        assert!(!placed.above);
        assert!(placed.origin.1 >= 38.0);
    }

    #[test]
    fn transcript_width_follows_the_display() {
        assert_eq!(hud_text_width(1512.0), 756.0);
        assert_eq!(hud_text_width(800.0), HUD_TEXT_MIN);
        assert_eq!(hud_text_width(3840.0), HUD_TEXT_MAX);
    }

    #[test]
    fn narrow_display_never_goes_negative() {
        let small = Screen {
            width: 400.0,
            height: 300.0,
            usable_top: 24.0,
            menu_bar_h: 24.0,
        };
        assert_eq!(
            hud_origin(Hud::Notch, small, size(), None),
            Some((0.0, 24.0))
        );
    }
}
