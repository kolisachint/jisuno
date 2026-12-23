//! Where the running `jisuno` binary is.

use std::path::PathBuf;

/// The path of this binary, for starting it again (the model process, the
/// login item, the Hyprland binds).
///
/// Linux reports `… (deleted)` once an update replaced the file under the
/// running app. The new file has the old name, so that name still works.
pub fn path() -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    #[cfg(target_os = "linux")]
    if let Some(replaced) = without_deleted(&exe) {
        return Ok(replaced);
    }
    Ok(exe)
}

#[cfg(target_os = "linux")]
fn without_deleted(exe: &std::path::Path) -> Option<PathBuf> {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let path = exe.as_os_str().as_bytes().strip_suffix(b" (deleted)")?;
    Some(PathBuf::from(OsStr::from_bytes(path)))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn an_update_under_the_running_app_keeps_the_path() {
        assert_eq!(
            without_deleted(Path::new("/usr/bin/jisuno (deleted)")),
            Some("/usr/bin/jisuno".into())
        );
        assert_eq!(without_deleted(Path::new("/usr/bin/jisuno")), None);
    }
}
