//! `window.focus {window}` and `window.tile {window, place}`.
//!
//! `window` is a [`ResolvedWindow`][super::ResolvedWindow]: a workspace
//! window id resolved to app + title, or a running app name. Focus activates
//! the app and raises the matching `AXWindow` (title match when given).
//! Tile computes the [`Place`][jisuno_logic::voice_control::Place] frame on
//! the screen holding the window from that screen's `visibleFrame` (menu bar
//! and Dock excluded), converts to AX coordinates (top-left origin), and sets
//! `AXPosition` + `AXSize`.

use jisuno_logic::voice_control::Place;

#[cfg(any(target_os = "linux", test))]
use super::geom::{self, Rect};
use super::ResolvedWindow;

/// Focus the window: activate the app, raise the matching window.
pub(crate) fn focus_window(resolved: &ResolvedWindow) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::focus_window(resolved)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = resolved;
        Err("jisuno-platform: macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        macos::focus_window(resolved)
    }
}

/// Move and resize the window to `place` on the screen holding it.
pub(crate) fn tile_window(resolved: &ResolvedWindow, place: Place) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    {
        linux::tile_window(resolved, place)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = (resolved, place);
        Err("jisuno-platform: macOS only".to_string())
    }
    #[cfg(target_os = "macos")]
    {
        macos::tile_window(resolved, place)
    }
}

#[cfg(any(target_os = "linux", test))]
/// `place` inside `usable` (`x, y, w, h`, top-left origin, y down). The
/// shared place math works bottom-left, so the y axis is flipped around
/// it. Pure: unit-tested on all OSes.
fn place_top_left(usable: (f64, f64, f64, f64), place: Place) -> (f64, f64, f64, f64) {
    let (x, y, w, h) = usable;
    let flipped = Rect {
        x,
        y: -(y + h),
        w,
        h,
    };
    let placed = geom::place_frame(flipped, place);
    (placed.x, -(placed.y + placed.h), placed.w, placed.h)
}

/// Hyprland: windows are found with `hyprctl clients -j`, focused and moved
/// by address, and tiled with pixel dispatches on the monitor's usable area.
#[cfg(target_os = "linux")]
pub(crate) mod linux {
    use std::time::Duration;

    use jisuno_logic::voice_control::Place;

    use super::super::{app, ResolvedWindow};
    use super::place_top_left;
    use crate::hyprctl::{self, Client};

    fn no_window(resolved: &ResolvedWindow) -> String {
        format!("no window \"{}\"", resolved.label)
    }

    /// The matching client now, if any.
    pub(crate) fn find_client(resolved: &ResolvedWindow) -> Option<Client> {
        let clients = hyprctl::clients().ok()?;
        hyprctl::find_client(&clients, &resolved.app, resolved.title.as_deref()).cloned()
    }

    /// The matching client, launching the app and polling briefly when it is
    /// not running (workspace defs name apps that may be closed).
    fn ensure_client(resolved: &ResolvedWindow) -> Result<Client, String> {
        if let Some(client) = find_client(resolved) {
            return Ok(client);
        }
        app::open_app(&resolved.app, None)?;
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(100));
            if let Some(client) = find_client(resolved) {
                return Ok(client);
            }
        }
        Err(no_window(resolved))
    }

    pub(super) fn focus_window(resolved: &ResolvedWindow) -> Result<(), String> {
        let client = ensure_client(resolved)?;
        hyprctl::dispatch("focuswindow", &format!("address:{}", client.address))
            .map_err(|error| format!("{} ({error:#})", no_window(resolved)))
    }

    pub(super) fn tile_window(resolved: &ResolvedWindow, place: Place) -> Result<(), String> {
        let client = ensure_client(resolved)?;
        let monitors = hyprctl::monitors().map_err(|error| format!("tile failed: {error:#}"))?;
        let monitor = client
            .monitor
            .and_then(|id| monitors.iter().find(|monitor| monitor.id == id))
            .or_else(|| hyprctl::focused_monitor(&monitors))
            .ok_or_else(|| "tile failed: no monitor".to_string())?;
        let (x, y, w, h) = place_top_left(monitor.usable_rect(), place);
        let address = format!("address:{}", client.address);
        let dispatch = |name: &str, arg: String| {
            hyprctl::dispatch(name, &arg).map_err(|error| format!("tile failed: {error:#}"))
        };
        if !client.floating {
            // Pixel moves only apply to floating windows.
            dispatch("togglefloating", address.clone())?;
        }
        dispatch(
            "resizewindowpixel",
            format!("exact {} {},{address}", w.round() as i64, h.round() as i64),
        )?;
        dispatch(
            "movewindowpixel",
            format!("exact {} {},{address}", x.round() as i64, y.round() as i64),
        )
    }
}

/// Snapshot of one display for [`super::geom`] math: full and visible frames
/// in Cocoa coordinates (bottom-left origin).
#[cfg(target_os = "macos")]
pub(crate) struct ScreenInfo {
    pub(crate) frame: super::geom::Rect,
    pub(crate) visible: super::geom::Rect,
    /// Primary screen's max Y: the AX coordinate flip line.
    pub(crate) primary_top: f64,
}

#[cfg(target_os = "macos")]
pub(crate) mod macos {
    use super::super::ax::macos as axm;
    use super::super::geom;
    use super::*;

    fn no_window(resolved: &ResolvedWindow) -> String {
        format!("no window \"{}\"", resolved.label)
    }

    /// Launch the app when it is not running (workspace defs name apps that
    /// may be closed), then return its pid.
    pub(crate) fn ensure_running(resolved: &ResolvedWindow) -> Result<i32, String> {
        if let Some(pid) = axm::pid_for_app(&resolved.app) {
            return Ok(pid);
        }
        super::super::app::open_app(&resolved.app, None)?;
        // The app was just launched: poll briefly for its first window.
        // (Longer waits are the `wait` step's job.)
        for _ in 0..20 {
            if let Some(pid) = axm::pid_for_app(&resolved.app) {
                return Ok(pid);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        Err(no_window(resolved))
    }

    /// Activate the app (no-op when it is already frontmost).
    pub(crate) fn activate(pid: i32) {
        use objc2_app_kit::{NSApplicationActivationOptions, NSRunningApplication};

        if let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(pid) {
            let options = NSApplicationActivationOptions::ActivateAllWindows;
            app.activateWithOptions(options);
        }
    }

    /// Snapshot every display. Index 0 is the main screen. Empty off the
    /// main thread or with no displays.
    pub(crate) fn screens() -> Vec<ScreenInfo> {
        use objc2::MainThreadMarker;
        use objc2_app_kit::NSScreen;

        let Some(mtm) = MainThreadMarker::new() else {
            return Vec::new();
        };

        let main_frame = NSScreen::mainScreen(mtm).map(|screen| {
            let frame = screen.frame();
            geom::Rect {
                x: frame.origin.x,
                y: frame.origin.y,
                w: frame.size.width,
                h: frame.size.height,
            }
        });
        let primary_top = main_frame.map(geom::primary_top).unwrap_or(0.0);
        NSScreen::screens(mtm)
            .iter()
            .map(|screen| {
                let frame = screen.frame();
                let visible = screen.visibleFrame();
                ScreenInfo {
                    frame: geom::Rect {
                        x: frame.origin.x,
                        y: frame.origin.y,
                        w: frame.size.width,
                        h: frame.size.height,
                    },
                    visible: geom::Rect {
                        x: visible.origin.x,
                        y: visible.origin.y,
                        w: visible.size.width,
                        h: visible.size.height,
                    },
                    primary_top,
                }
            })
            .collect()
    }

    /// AX-space frame for `place` on the screen holding the window element:
    /// read `AXPosition`, pick the containing screen (main screen fallback),
    /// run [`geom::place_frame`] on its visible rect, flip to AX coordinates.
    pub(crate) fn target_frame_ax(
        element: *const std::ffi::c_void,
        place: Place,
        screens: &[ScreenInfo],
    ) -> Option<geom::Rect> {
        let screen = match axm::read_point(element).ok().flatten() {
            Some([x, y]) => {
                // `AXPosition` is top-left origin: flip to Cocoa for picking.
                let (cx, _) = geom::ax_point_to_cocoa(x, y, screens.first()?.primary_top);
                let cy = screens.first()?.primary_top - y;
                let index = geom::screen_at(
                    &screens
                        .iter()
                        .map(|screen| screen.frame)
                        .collect::<Vec<_>>(),
                    cx,
                    cy,
                )
                .unwrap_or(0);
                screens.get(index)?
            }
            None => screens.first()?,
        };
        let frame = geom::place_frame(screen.visible, place);
        Some(geom::cocoa_to_ax(frame, screen.primary_top))
    }

    pub(super) fn focus_window(resolved: &ResolvedWindow) -> Result<(), String> {
        let pid = ensure_running(resolved)?;
        activate(pid);
        // The window may still be opening: poll briefly, then raise it.
        let mut found = None;
        for _ in 0..20 {
            match axm::find_window_element(resolved) {
                Ok((windows, element)) => {
                    found = Some((windows, element));
                    break;
                }
                Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
            }
        }
        let Some((windows, element)) = found else {
            return Err(no_window(resolved));
        };
        // Keep the list alive across the raise (see `ax::press`).
        let _windows = windows;
        if axm::perform(element, "AXRaise") != axm::AX_OK {
            return Err(no_window(resolved));
        }
        Ok(())
    }

    pub(super) fn tile_window(resolved: &ResolvedWindow, place: Place) -> Result<(), String> {
        if crate::permissions::accessibility() != crate::permissions::PermissionState::Granted {
            return Err("tile failed: no permission".to_string());
        }
        let pid = ensure_running(resolved)?;
        activate(pid);
        let (windows, element) =
            axm::find_window_element(resolved).map_err(|_| no_window(resolved))?;
        // Keep the list alive across the reads and writes below.
        let _windows = windows;
        let screens = screens();
        if screens.is_empty() {
            return Err("tile failed: no permission".to_string());
        }
        let Some(frame) = target_frame_ax(element, place, &screens) else {
            return Err(no_window(resolved));
        };
        // The trust check above covers the permission case; any set failure
        // surfaces under the same spec reason.
        if axm::set_frame_ax(element, frame.x, frame.y, frame.w, frame.h) != axm::AX_OK {
            return Err("tile failed: no permission".to_string());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use jisuno_logic::voice_control::Place;

    use super::place_top_left;

    #[test]
    fn halves_follow_the_usable_area_top_left() {
        // Usable area under a 40 px bar on a 2560x1440 monitor.
        let usable = (0.0, 40.0, 2560.0, 1400.0);
        assert_eq!(place_top_left(usable, Place::Full), usable);
        assert_eq!(
            place_top_left(usable, Place::LeftHalf),
            (0.0, 40.0, 1280.0, 1400.0)
        );
        assert_eq!(
            place_top_left(usable, Place::RightHalf),
            (1280.0, 40.0, 1280.0, 1400.0)
        );
        assert_eq!(
            place_top_left(usable, Place::TopHalf),
            (0.0, 40.0, 2560.0, 700.0)
        );
        assert_eq!(
            place_top_left(usable, Place::BottomHalf),
            (0.0, 740.0, 2560.0, 700.0)
        );
        assert_eq!(
            place_top_left(usable, Place::LeftTop),
            (0.0, 40.0, 1280.0, 700.0)
        );
        assert_eq!(
            place_top_left(usable, Place::RightBottom),
            (1280.0, 740.0, 1280.0, 700.0)
        );
    }
}
