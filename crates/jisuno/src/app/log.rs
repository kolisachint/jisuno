//! The log: time-stamped lines on stderr, which goes to a file when the app
//! runs without a terminal.

use std::sync::OnceLock;
use std::time::{Duration, Instant};

use super::state::AppState;

pub(crate) fn stamp(start: Instant, msg: &str) {
    let e = start.elapsed();
    eprintln!(
        "[{:02}:{:02}.{:03}] {msg}",
        e.as_secs() / 60,
        e.as_secs() % 60,
        e.subsec_millis()
    );
}

/// The log file rotates to `jisuno.log.1` above this size: at startup, and
/// while running (`poll_log_size`).
const LOG_MAX_BYTES: u64 = 5 * 1024 * 1024;

/// How often the running app checks the log size.
const LOG_CHECK_EVERY: Duration = Duration::from_secs(600);

const LOG_FILE: &str = "jisuno.log";

/// The log file stderr was redirected to, set once by `redirect_stderr_to_log`.
static LOG_PATH: OnceLock<std::path::PathBuf> = OnceLock::new();

/// `~/Library/Logs/Jisuno` under `home`. Pure: unit-tested below.
fn log_dir(home: &std::path::Path) -> std::path::PathBuf {
    if cfg!(target_os = "linux") {
        return home.join(".local").join("state").join("jisuno");
    }
    home.join("Library").join("Logs").join("Jisuno")
}

/// Launched without a terminal (Finder, `open`, login item): send stderr to
/// `~/Library/Logs/Jisuno/jisuno.log` (`~/.local/state/jisuno/jisuno.log` on
/// Linux), appending. A log over 5 MB moves to
/// `jisuno.log.1` first. A terminal keeps stderr as it is. Best effort: a
/// failure here leaves stderr where it was.
pub(crate) fn redirect_stderr_to_log() {
    use std::os::unix::io::AsRawFd;

    // SAFETY: a pure query on fd 2.
    if unsafe { libc::isatty(libc::STDERR_FILENO) } == 1 {
        return;
    }
    let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) else {
        return;
    };
    let dir = log_dir(std::path::Path::new(&home));
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let path = dir.join(LOG_FILE);
    let too_big = std::fs::metadata(&path).is_ok_and(|m| m.len() > LOG_MAX_BYTES);
    if too_big {
        let _ = std::fs::rename(&path, dir.join("jisuno.log.1"));
    }
    let Some(file) = open_log(&path) else {
        return;
    };
    // SAFETY: both descriptors are open; dup2 copies the file into fd 2, and
    // `file` can close afterwards.
    unsafe {
        libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO);
    }
    let _ = LOG_PATH.set(path);
}

fn open_log(path: &std::path::Path) -> Option<std::fs::File> {
    use std::os::unix::fs::OpenOptionsExt;

    std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(path)
        .ok()
}

/// Rotate while running: over `LOG_MAX_BYTES`, the file moves to
/// `jisuno.log.1` and a new `jisuno.log` is opened on fd 2. No-op when stderr
/// is not the log file (a terminal, or a failed redirect).
fn rotate_log_if_big() {
    use std::os::unix::io::AsRawFd;

    let Some(path) = LOG_PATH.get() else {
        return;
    };
    if !std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_MAX_BYTES) {
        return;
    }
    let Some(dir) = path.parent() else {
        return;
    };
    if std::fs::rename(path, dir.join("jisuno.log.1")).is_err() {
        return;
    }
    let Some(file) = open_log(path) else {
        return;
    };
    // SAFETY: as in `redirect_stderr_to_log`; the old fd 2 target is closed
    // by dup2.
    unsafe {
        libc::dup2(file.as_raw_fd(), libc::STDERR_FILENO);
    }
}

impl AppState {
    /// Check the log's size now and then: one metadata call.
    pub(crate) fn poll_log_size(&mut self) {
        if self.log_checked_at.elapsed() >= LOG_CHECK_EVERY {
            self.log_checked_at = Instant::now();
            rotate_log_if_big();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn log_dir_is_under_platform_log_home() {
        let home = std::path::Path::new("/home/x");
        let expected = if cfg!(target_os = "linux") {
            "/home/x/.local/state/jisuno"
        } else {
            "/home/x/Library/Logs/Jisuno"
        };
        assert_eq!(super::log_dir(home), std::path::PathBuf::from(expected));
    }
}
