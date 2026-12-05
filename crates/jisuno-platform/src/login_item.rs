//! Launch at login: register or unregister the app through
//! `SMAppService.mainAppService` (macOS 13+).
//!
//! Registration works only for a bundled, signed app. The caller checks
//! [`in_app_bundle`] first and logs instead of failing when the app runs
//! unbundled (`cargo run`).
//!
//! Linux: an XDG autostart entry, `~/.config/autostart/jisuno.desktop`, that
//! runs `<jisuno> app`. Omarchy's uwsm session honours it. No bundle needed.

use std::path::Path;

/// True when `exe` sits in `<Name>.app/Contents/MacOS/`. Pure: unit-tested on all OSes.
pub fn is_app_bundle_exe(exe: &Path) -> bool {
    let Some(macos) = exe.parent() else {
        return false;
    };
    let Some(contents) = macos.parent() else {
        return false;
    };
    let Some(app) = contents.parent() else {
        return false;
    };
    macos.file_name().is_some_and(|n| n == "MacOS")
        && contents.file_name().is_some_and(|n| n == "Contents")
        && app.extension().is_some_and(|e| e == "app")
}

/// True when the running executable is inside an app bundle (macOS). Always
/// true on Linux, where an autostart entry can point at any installed
/// binary. False elsewhere.
pub fn in_app_bundle() -> bool {
    #[cfg(target_os = "macos")]
    {
        std::env::current_exe().is_ok_and(|exe| is_app_bundle_exe(&exe))
    }
    #[cfg(target_os = "linux")]
    {
        true
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

/// Register (`true`) or unregister (`false`) the main app as a login item.
pub fn set_enabled(enabled: bool) -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        macos::set_enabled(enabled)
    }
    #[cfg(target_os = "linux")]
    {
        linux::set_enabled(enabled)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = enabled;
        Err(anyhow::anyhow!("jisuno-platform: macOS only"))
    }
}

/// Pure: quote one `Exec=` argument for a desktop entry. Plain paths pass
/// through; anything else is double-quoted with `"`, `` ` ``, `$` and `\`
/// escaped, and `%` doubled (it starts a field code).
#[cfg(any(target_os = "linux", test))]
pub fn exec_quote(arg: &str) -> String {
    let plain = arg
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "/._-+,:=@".contains(c));
    if plain && !arg.is_empty() {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    for c in arg.chars() {
        match c {
            '"' | '`' | '$' | '\\' => {
                out.push('\\');
                out.push(c);
            }
            '%' => out.push_str("%%"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Pure: the autostart `.desktop` file body that starts `exe app`.
#[cfg(any(target_os = "linux", test))]
pub fn desktop_entry(exe: &Path) -> String {
    format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=Jisuno\n\
         Comment=Offline voice-to-text\n\
         Exec={} app\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n",
        exec_quote(&exe.to_string_lossy())
    )
}

/// `$XDG_CONFIG_HOME/autostart/jisuno.desktop` (`~/.config` when unset).
#[cfg(any(target_os = "linux", test))]
pub fn autostart_path(
    config_home: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    let config = match config_home.filter(|dir| !dir.is_empty()) {
        Some(dir) => std::path::PathBuf::from(dir),
        None => std::path::PathBuf::from(home.filter(|dir| !dir.is_empty())?).join(".config"),
    };
    Some(config.join("autostart").join("jisuno.desktop"))
}

#[cfg(target_os = "linux")]
mod linux {
    use anyhow::{anyhow, Context, Result};

    use super::{autostart_path, desktop_entry};

    pub(super) fn set_enabled(enabled: bool) -> Result<()> {
        let path = autostart_path(
            std::env::var_os("XDG_CONFIG_HOME").as_deref(),
            std::env::var_os("HOME").as_deref(),
        )
        .ok_or_else(|| anyhow!("neither XDG_CONFIG_HOME nor HOME is set"))?;
        if enabled {
            let exe = std::env::current_exe().context("locating the jisuno binary")?;
            let parent = path.parent().context("autostart path has no parent")?;
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
            std::fs::write(&path, desktop_entry(&exe))
                .with_context(|| format!("writing {}", path.display()))?;
            return Ok(());
        }
        match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error).with_context(|| format!("removing {}", path.display())),
        }
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use anyhow::{anyhow, Result};
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2_foundation::NSError;

    #[link(name = "ServiceManagement", kind = "framework")]
    extern "C" {}

    pub(super) fn set_enabled(enabled: bool) -> Result<()> {
        let class = AnyClass::get(c"SMAppService")
            .ok_or_else(|| anyhow!("SMAppService is unavailable (macOS 13 or later)"))?;
        // SAFETY: `mainAppService` is a class method returning the shared service object.
        let service: Retained<AnyObject> = unsafe { msg_send![class, mainAppService] };
        // SAFETY: `status` is an NSInteger property (0 not registered, 1 enabled,
        // 2 requires approval, 3 not found).
        let status: isize = unsafe { msg_send![&*service, status] };
        let registered = status == 1 || status == 2;
        if registered == enabled {
            return Ok(());
        }
        let mut error: *mut NSError = std::ptr::null_mut();
        // SAFETY: both selectors take one `NSError **` out-parameter and return BOOL.
        let ok: Bool = unsafe {
            if enabled {
                msg_send![&*service, registerAndReturnError: &mut error]
            } else {
                msg_send![&*service, unregisterAndReturnError: &mut error]
            }
        };
        if ok.as_bool() {
            return Ok(());
        }
        // SAFETY: on failure the out-parameter holds an autoreleased NSError; retain it.
        let reason = unsafe { Retained::retain(error) }
            .map(|e| e.localizedDescription().to_string())
            .unwrap_or_else(|| "unknown error".to_string());
        Err(anyhow!("{reason}"))
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn bundle_exe_path_is_detected() {
        assert!(is_app_bundle_exe(Path::new(
            "/Applications/Jisuno.app/Contents/MacOS/jisuno"
        )));
        assert!(!is_app_bundle_exe(Path::new(
            "/Users/me/github/jisuno/target/release/jisuno"
        )));
        assert!(!is_app_bundle_exe(Path::new(
            "/Applications/Jisuno/Contents/MacOS/jisuno"
        )));
        assert!(!is_app_bundle_exe(Path::new("/Jisuno.app/MacOS/jisuno")));
    }

    #[test]
    fn exec_quote_leaves_plain_paths_and_quotes_the_rest() {
        assert_eq!(exec_quote("/home/u/bin/jisuno"), "/home/u/bin/jisuno");
        assert_eq!(
            exec_quote("/home/u/My Apps/jisuno"),
            "\"/home/u/My Apps/jisuno\""
        );
        assert_eq!(exec_quote("/x/$HOME\"q\"`"), "\"/x/\\$HOME\\\"q\\\"\\`\"");
        assert_eq!(exec_quote("/x/100%"), "\"/x/100%%\"");
        assert_eq!(exec_quote(""), "\"\"");
    }

    #[test]
    fn desktop_entry_starts_the_app_subcommand() {
        let entry = desktop_entry(Path::new("/home/u/.local/bin/jisuno"));
        assert!(entry.starts_with("[Desktop Entry]\nType=Application\n"));
        assert!(entry.contains("\nExec=/home/u/.local/bin/jisuno app\n"));
        assert!(entry.contains("\nTerminal=false\n"));
    }

    #[test]
    fn autostart_path_prefers_xdg_config_home() {
        use std::ffi::OsStr;
        assert_eq!(
            autostart_path(Some(OsStr::new("/cfg")), Some(OsStr::new("/home/u"))),
            Some(Path::new("/cfg/autostart/jisuno.desktop").to_path_buf())
        );
        assert_eq!(
            autostart_path(Some(OsStr::new("")), Some(OsStr::new("/home/u"))),
            Some(Path::new("/home/u/.config/autostart/jisuno.desktop").to_path_buf())
        );
        assert_eq!(autostart_path(None, None), None);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn in_app_bundle_is_true_on_linux() {
        assert!(in_app_bundle());
    }

    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    #[test]
    fn stubs_on_other_oses() {
        assert!(!in_app_bundle());
        assert!(set_enabled(true).is_err());
    }
}
