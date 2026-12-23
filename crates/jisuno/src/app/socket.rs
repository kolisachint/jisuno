//! Control socket server: one-line JSON over
//! `~/Library/Application Support/jisuno/jisuno.sock` (macOS) or
//! `$XDG_RUNTIME_DIR/jisuno/jisuno.sock` (Linux).
//!
//! The listener runs on its own thread with a [`SocketSnapshot`] refreshed by
//! the tick; actions travel back as [`HookRequest`]s so the tick owns all
//! state. Connections are served one at a time, in accept order; the socket is
//! `0600`, removed on quit, and a stale file is replaced at startup.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::PathBuf;
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use crate::app::model::ModelState;
use crate::ipc::{self, ClientError, RecentLine, Request, Response, Window};
use jisuno_ui::status_model::Fix;

/// What a client asked the app to do; the tick performs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HookRequest {
    WarmModel,
    UnloadModel,
    /// The dictation key went down or up.
    Dictate {
        down: bool,
    },
    Cancel,
    Open(Window),
    Fix(Fix),
    CopyRecent(usize),
    Quit,
}

/// Read and write timeout per connection: a client that stalls cannot hold
/// up the listener for longer than this.
const CONN_TIMEOUT: Duration = Duration::from_secs(2);

/// Longest request line accepted, in bytes (newline included). A longer line
/// is cut off here and fails to decode.
const MAX_LINE: u64 = 4 * 1024;

/// What the listener answers from, refreshed by the tick. `rss_mb` is the
/// helper child's memory while the model is warm; `None` falls back to this
/// process.
#[derive(Debug, Clone, PartialEq, Default)]
pub(crate) struct SocketSnapshot {
    /// The registry model id (`parakeet-tdt-0.6b-v3-int8`).
    pub(crate) model: String,
    /// Streaming latency of a cache-aware model, in ms.
    pub(crate) latency_ms: Option<u32>,
    pub(crate) state: String,
    pub(crate) rss_mb: Option<u64>,
    /// Recording or transcribing: unload is refused (the hold would lose its audio).
    pub(crate) busy: bool,
    /// Newest first.
    pub(crate) recent: Vec<RecentLine>,
}

/// `warm` / `loading` / `unloaded` for the socket and the CLI.
pub(crate) fn state_name(state: &ModelState) -> &'static str {
    match state {
        ModelState::Warm => "warm",
        ModelState::Loading { .. } => "loading",
        ModelState::Unloaded | ModelState::Failed => "unloaded",
    }
}

/// This process's peak memory in MiB. `ru_maxrss` is bytes on macOS and KiB on
/// Linux.
fn process_rss_mb() -> u64 {
    // SAFETY: a zeroed rusage is a valid out-parameter for this query.
    let usage = unsafe {
        let mut usage: libc::rusage = std::mem::zeroed();
        if libc::getrusage(libc::RUSAGE_SELF, &mut usage) != 0 {
            return 0;
        }
        usage
    };
    let per_mib = if cfg!(target_os = "macos") {
        1024 * 1024
    } else {
        1024
    };
    usage.ru_maxrss.max(0) as u64 / per_mib
}

fn answer(request: &Request, snapshot: &SocketSnapshot) -> (Response, Option<HookRequest>) {
    match request {
        Request::Status => (
            Response::status(
                snapshot.model.clone(),
                snapshot.latency_ms,
                &snapshot.state,
                snapshot.rss_mb.unwrap_or_else(process_rss_mb),
            ),
            None,
        ),
        Request::Warm if crate::app::model::model_ready(&snapshot.model) => {
            (Response::ok(), Some(HookRequest::WarmModel))
        }
        Request::Warm => (Response::err("model not installed"), None),
        Request::Unload if snapshot.busy => (Response::err("busy"), None),
        Request::Unload => (Response::ok(), Some(HookRequest::UnloadModel)),
        Request::Dictate { down } => (Response::ok(), Some(HookRequest::Dictate { down: *down })),
        Request::Cancel => (Response::ok(), Some(HookRequest::Cancel)),
        Request::Open { window } => (Response::ok(), Some(HookRequest::Open(*window))),
        Request::Fix { fix } => match Fix::from_id(fix) {
            Some(fix) => (Response::ok(), Some(HookRequest::Fix(fix))),
            None => (Response::err(format!("no fix named {fix}")), None),
        },
        Request::Recent => (Response::recent(snapshot.recent.clone()), None),
        Request::Copy { index } if *index < snapshot.recent.len() => {
            (Response::ok(), Some(HookRequest::CopyRecent(*index)))
        }
        Request::Copy { .. } => (Response::err("no such dictation"), None),
        Request::Quit => (Response::ok(), Some(HookRequest::Quit)),
    }
}

fn handle(stream: UnixStream, snapshot: &SocketSnapshot, hook_tx: &mpsc::Sender<HookRequest>) {
    let mut line = String::new();
    let timeouts = stream
        .set_read_timeout(Some(CONN_TIMEOUT))
        .and_then(|()| stream.set_write_timeout(Some(CONN_TIMEOUT)));
    if timeouts.is_err() {
        return;
    }
    let response = {
        let mut reader = BufReader::new((&stream).take(MAX_LINE));
        match reader.read_line(&mut line) {
            Ok(_) => match Request::decode_line(&line) {
                Ok(request) => {
                    let (response, hook) = answer(&request, snapshot);
                    if let Some(hook) = hook {
                        let _ = hook_tx.send(hook);
                    }
                    response
                }
                Err(message) => Response::err(message),
            },
            Err(e) => Response::err(format!("{e}")),
        }
    };
    let mut stream = stream;
    let _ = stream.write_all(response.encode_line().as_bytes());
}

/// Bind the socket, replacing a stale file. Only a refused connect (no
/// listener) counts as stale. Anything else means another instance is alive:
/// [`std::io::ErrorKind::AddrInUse`] is returned so the second instance exits
/// instead of stealing the socket. Returns the path for removal on quit.
pub(crate) fn start(
    snapshot: Arc<Mutex<SocketSnapshot>>,
    hook_tx: mpsc::Sender<HookRequest>,
) -> std::io::Result<PathBuf> {
    let path = ipc::socket_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if path.exists() {
        match ipc::send(&Request::Status) {
            Err(ClientError::NotRunning) => {}
            Ok(_) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    "another Jisuno instance is running",
                ));
            }
            Err(ClientError::Failed(message)) => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::AddrInUse,
                    format!(
                        "another Jisuno instance is not answering on the control socket ({message})"
                    ),
                ));
            }
        }
    }
    let _ = std::fs::remove_file(&path);
    // Bind under umask 077 so the socket is never world-accessible, even for
    // the instant before the explicit chmod below.
    let old_umask = unsafe { libc::umask(0o077) };
    let bound = UnixListener::bind(&path);
    unsafe { libc::umask(old_umask) };
    let listener = bound?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(stream) = conn else {
                break;
            };
            // Handled inline, never on a thread per connection: hold edges
            // (`dictate-start` then `dictate-stop`) must reach `hook_tx` in the
            // order the clients sent them, or the mic can be left recording.
            // `handle` bounds each connection by CONN_TIMEOUT, so a stalled
            // client delays the queue for at most that long.
            let guard = snapshot.lock().unwrap_or_else(|e| e.into_inner()).clone();
            handle(stream, &guard, &hook_tx);
        }
    });
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hook(request: Request, snapshot: &SocketSnapshot) -> Option<HookRequest> {
        let (response, hook) = answer(&request, snapshot);
        assert_eq!(response.ok, hook.is_some(), "{request:?}");
        hook
    }

    #[test]
    fn requests_reach_the_tick_or_say_why_not() {
        let mut snapshot = SocketSnapshot::default();
        assert_eq!(
            hook(Request::Dictate { down: true }, &snapshot),
            Some(HookRequest::Dictate { down: true })
        );
        let fix = |name: &str| Request::Fix { fix: name.into() };
        assert_eq!(
            hook(fix("connect-key"), &snapshot),
            Some(HookRequest::Fix(Fix::ConnectKey))
        );
        assert_eq!(hook(fix("everything"), &snapshot), None);
        assert_eq!(hook(Request::Copy { index: 0 }, &snapshot), None);
        assert_eq!(
            hook(Request::Unload, &snapshot),
            Some(HookRequest::UnloadModel)
        );
        // A dictation in progress would lose its audio.
        snapshot.busy = true;
        assert_eq!(hook(Request::Unload, &snapshot), None);
    }

    #[test]
    fn this_process_uses_a_plausible_amount_of_memory() {
        assert!((1..100_000).contains(&process_rss_mb()));
    }
}
