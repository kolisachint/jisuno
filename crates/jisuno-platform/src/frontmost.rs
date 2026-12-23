//! Frontmost-app identity: who had focus at key-down, so the text goes into
//! the right app (`jisuno.md` §10 round 4.6).

/// The app in front. `bundle_id` is `None` for processes without one
/// (e.g. some menu-bar extras); the pid is always present.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppInfo {
    pub bundle_id: Option<String>,
    pub name: String,
    pub pid: i32,
}

/// The currently frontmost app, or `None` when it cannot be determined
/// (no UI session, or non-macOS).
pub fn frontmost_app() -> Option<AppInfo> {
    #[cfg(target_os = "linux")]
    {
        linux::frontmost_app()
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;

        // NOTE: call from the main thread; AppKit may misbehave otherwise.
        let workspace = NSWorkspace::sharedWorkspace();
        let app = workspace.frontmostApplication()?;
        Some(AppInfo {
            bundle_id: app.bundleIdentifier().map(|id| id.to_string()),
            name: app
                .localizedName()
                .map(|name| name.to_string())
                .unwrap_or_else(|| format!("pid {}", app.processIdentifier())),
            pid: app.processIdentifier(),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        None
    }
}

/// Hyprland: the focused window's class stands in for the app identity
/// (`bundle_id` and `name` are both the class; the pid is the client's).
#[cfg(target_os = "linux")]
mod linux {
    use super::AppInfo;
    use crate::hyprctl;

    pub(super) fn frontmost_app() -> Option<AppInfo> {
        // Without `hyprctl` (sway, other compositors) the focused app cannot be
        // named. Insertion still goes to the focused window, so report an
        // anonymous target rather than "focus lost".
        if !hyprctl::on_path("hyprctl") {
            return Some(AppInfo {
                bundle_id: None,
                name: "focused window".to_string(),
                pid: 0,
            });
        }
        // Hyprland with no focused window: `None`, as on macOS without a
        // frontmost app.
        let client = hyprctl::active_window().ok()??;
        Some(AppInfo {
            bundle_id: Some(client.class.clone()),
            name: client.class,
            pid: client.pid,
        })
    }
}
