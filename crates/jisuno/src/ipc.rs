//! Control socket protocol (`jisuno model ...`): one-line JSON requests and
//! responses over a Unix domain socket.
//!
//! Not app-gated, so the CLI builds on Linux: the client connects, sends one
//! [`Request`] line and reads one [`Response`] line. Any connect failure
//! means the app is not running ([`ClientError::NotRunning`]). The server
//! half lives in `app::socket` (macOS only).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// Socket timeout for one request: the server answers from a snapshot, so
/// this only fires when the app is wedged.
const IO_TIMEOUT: Duration = Duration::from_secs(2);

/// One-line JSON request. `{"cmd":"status"}` and friends.
///
/// The `key`, `toggle`, `pause`, `cancel`, `confirm` and `open` commands are
/// the Linux input path: Hyprland binds run `jisuno ctl ...`, which sends one
/// of these. The app turns them into the same events the macOS event tap
/// produces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "lowercase")]
pub enum Request {
    Status,
    Warm,
    Unload,
    /// Hold key edge: `{"cmd":"key","key":"dictate","down":true}`.
    Key {
        key: HoldKey,
        down: bool,
    },
    /// Hands-free toggle (⌃⌥Space): `{"cmd":"toggle"}`.
    Toggle,
    /// Pause/resume a hands-free session: `{"cmd":"pause"}`.
    Pause,
    /// Esc: `{"cmd":"cancel"}`.
    Cancel,
    /// Return in a confirm prompt: `{"cmd":"confirm"}`.
    Confirm,
    /// Open a window: `{"cmd":"open","window":"settings"}`.
    Open {
        window: Window,
    },
}

/// Hold keys reachable over the socket: `dictate` is Right ⌥, `command` is
/// Right ⌘.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HoldKey {
    Dictate,
    Command,
}

/// Windows `open` can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Window {
    Settings,
    Menu,
}

/// One-line JSON response. `status` fills every field;
/// `warm`/`unload` answer `{ok:true}`; failures answer `{ok:false,error}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Streaming latency of a cache-aware model, in ms. Absent for Parakeet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latency_ms: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_mb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Response {
    pub fn status(model: String, latency_ms: Option<u32>, state: &str, rss_mb: u64) -> Self {
        Self {
            ok: true,
            model: Some(model),
            latency_ms,
            state: Some(state.to_string()),
            rss_mb: Some(rss_mb),
            error: None,
        }
    }

    pub fn ok() -> Self {
        Self {
            ok: true,
            model: None,
            latency_ms: None,
            state: None,
            rss_mb: None,
            error: None,
        }
    }

    pub fn err(message: impl Into<String>) -> Self {
        Self {
            ok: false,
            model: None,
            latency_ms: None,
            state: None,
            rss_mb: None,
            error: Some(message.into()),
        }
    }

    /// The request line: JSON plus `\n`.
    pub fn encode_line(&self) -> String {
        let mut line =
            serde_json::to_string(self).unwrap_or_else(|_| r#"{"ok":false}"#.to_string());
        line.push('\n');
        line
    }
}

impl Request {
    /// The request line: JSON plus `\n`.
    pub fn encode_line(&self) -> String {
        let mut line =
            serde_json::to_string(self).unwrap_or_else(|_| r#"{"cmd":"status"}"#.to_string());
        line.push('\n');
        line
    }

    /// Parse one request line (trailing newline tolerated).
    pub fn decode_line(line: &str) -> Result<Self, String> {
        serde_json::from_str(line.trim()).map_err(|e| format!("bad request: {e}"))
    }
}

impl Response {
    /// Parse one response line (trailing newline tolerated).
    pub fn decode_line(line: &str) -> Result<Self, String> {
        serde_json::from_str(line.trim()).map_err(|e| format!("bad response: {e}"))
    }
}

/// The control socket: `~/Library/Application Support/jisuno/jisuno.sock` on
/// macOS, `$XDG_RUNTIME_DIR/jisuno/jisuno.sock` on Linux. A missing socket just
/// means "not running".
pub fn socket_path() -> PathBuf {
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default();
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    socket_path_for(cfg!(target_os = "macos"), &home, runtime.as_deref())
}

/// Pure form of [`socket_path`]. Linux without `XDG_RUNTIME_DIR` falls back to
/// `~/.local/state/jisuno/jisuno.sock`.
fn socket_path_for(macos: bool, home: &Path, runtime_dir: Option<&Path>) -> PathBuf {
    if macos {
        return home.join("Library/Application Support/jisuno/jisuno.sock");
    }
    match runtime_dir.filter(|dir| !dir.as_os_str().is_empty()) {
        Some(dir) => dir.join("jisuno").join("jisuno.sock"),
        None => home.join(".local/state/jisuno/jisuno.sock"),
    }
}

/// `jisuno ctl status --waybar` JSON from the socket, for builds that are not
/// Linux (Linux reads `status.json`; see `cli::run_ctl`). Always a line of
/// JSON, including when the app is down (waybar polls this).
#[cfg(not(target_os = "linux"))]
pub fn waybar_json(status: &Result<Response, ClientError>) -> String {
    let (text, class, tooltip) = match status {
        Ok(response) if response.ok => {
            let state = response.state.as_deref().unwrap_or("unknown");
            let model = response.model.as_deref().unwrap_or("no model");
            let mut tooltip = format!("Jisuno model: {model}\nState: {state}");
            if let Some(ms) = response.latency_ms {
                tooltip.push_str(&format!("\nLatency: {ms} ms"));
            }
            if let Some(rss) = response.rss_mb {
                tooltip.push_str(&format!("\nMemory: {rss} MB"));
            }
            (format!("jisuno {state}"), state.to_string(), tooltip)
        }
        Ok(response) => {
            let message = response.error.as_deref().unwrap_or("request failed");
            (
                "jisuno error".to_string(),
                "error".to_string(),
                message.to_string(),
            )
        }
        Err(ClientError::NotRunning) => (
            "jisuno off".to_string(),
            "off".to_string(),
            "Jisuno is not running".to_string(),
        ),
        Err(ClientError::Failed(message)) => (
            "jisuno error".to_string(),
            "error".to_string(),
            message.clone(),
        ),
    };
    serde_json::json!({ "text": text, "tooltip": tooltip, "class": class }).to_string()
}

/// Why a `model` command failed.
#[derive(Debug)]
pub enum ClientError {
    /// No socket: the app is not running.
    NotRunning,
    /// Connected but the exchange failed.
    Failed(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotRunning => write!(f, "Jisuno is not running"),
            Self::Failed(message) => write!(f, "{message}"),
        }
    }
}

/// Send one request, read one response. Any connect failure — missing file,
/// stale socket, refused — is [`ClientError::NotRunning`].
pub fn send(request: &Request) -> Result<Response, ClientError> {
    let stream = UnixStream::connect(socket_path()).map_err(|_| ClientError::NotRunning)?;
    stream
        .set_write_timeout(Some(IO_TIMEOUT))
        .and_then(|()| stream.set_read_timeout(Some(IO_TIMEOUT)))
        .map_err(|e| ClientError::Failed(format!("{e:#}")))?;
    let mut stream = stream;
    stream
        .write_all(request.encode_line().as_bytes())
        .map_err(|e| ClientError::Failed(format!("{e:#}")))?;
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(|e| ClientError::Failed(format!("{e:#}")))?;
    Response::decode_line(&line).map_err(ClientError::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_lines() {
        assert_eq!(Request::Status.encode_line(), "{\"cmd\":\"status\"}\n");
        assert_eq!(Request::Warm.encode_line(), "{\"cmd\":\"warm\"}\n");
        assert_eq!(Request::Unload.encode_line(), "{\"cmd\":\"unload\"}\n");
        assert_eq!(
            Request::decode_line("{\"cmd\":\"warm\"}\n"),
            Ok(Request::Warm)
        );
        assert!(Request::decode_line("{\"cmd\":\"nuke\"}").is_err());
        assert!(Request::decode_line("not json").is_err());
    }

    #[test]
    fn response_round_trip() {
        let status = Response::status("parakeet-tdt-0.6b-v3-int8".to_string(), None, "warm", 912);
        let line = status.encode_line();
        assert_eq!(
            line,
            "{\"ok\":true,\"model\":\"parakeet-tdt-0.6b-v3-int8\",\"state\":\"warm\",\"rss_mb\":912}\n"
        );
        assert_eq!(Response::decode_line(&line), Ok(status));

        // A cache-aware model carries its latency; Parakeet omits the key.
        let nemotron = Response::status(
            "nemotron-speech-streaming-en-0.6b-int8".to_string(),
            Some(560),
            "warm",
            1046,
        );
        let line = nemotron.encode_line();
        assert!(line.contains("\"latency_ms\":560"), "{line}");
        assert_eq!(Response::decode_line(&line), Ok(nemotron));

        let ok = Response::ok();
        assert_eq!(ok.encode_line(), "{\"ok\":true}\n");
        assert_eq!(Response::decode_line("{\"ok\":true}\n"), Ok(ok));

        let err = Response::err("model not installed");
        assert_eq!(
            err.encode_line(),
            "{\"ok\":false,\"error\":\"model not installed\"}\n"
        );
        assert_eq!(Response::decode_line(&err.encode_line()), Ok(err));
    }

    #[test]
    fn socket_path_shape() {
        let path = socket_path();
        assert!(path.ends_with("jisuno.sock"));
    }

    #[test]
    fn socket_path_per_platform() {
        let home = Path::new("/home/u");
        assert_eq!(
            socket_path_for(true, home, Some(Path::new("/run/user/1000"))),
            PathBuf::from("/home/u/Library/Application Support/jisuno/jisuno.sock")
        );
        assert_eq!(
            socket_path_for(false, home, Some(Path::new("/run/user/1000"))),
            PathBuf::from("/run/user/1000/jisuno/jisuno.sock")
        );
        assert_eq!(
            socket_path_for(false, home, None),
            PathBuf::from("/home/u/.local/state/jisuno/jisuno.sock")
        );
        assert_eq!(
            socket_path_for(false, home, Some(Path::new(""))),
            PathBuf::from("/home/u/.local/state/jisuno/jisuno.sock")
        );
    }

    #[test]
    fn input_request_lines() {
        assert_eq!(
            Request::Key {
                key: HoldKey::Dictate,
                down: true
            }
            .encode_line(),
            "{\"cmd\":\"key\",\"key\":\"dictate\",\"down\":true}\n"
        );
        assert_eq!(
            Request::Key {
                key: HoldKey::Command,
                down: false
            }
            .encode_line(),
            "{\"cmd\":\"key\",\"key\":\"command\",\"down\":false}\n"
        );
        assert_eq!(Request::Toggle.encode_line(), "{\"cmd\":\"toggle\"}\n");
        assert_eq!(Request::Pause.encode_line(), "{\"cmd\":\"pause\"}\n");
        assert_eq!(Request::Cancel.encode_line(), "{\"cmd\":\"cancel\"}\n");
        assert_eq!(Request::Confirm.encode_line(), "{\"cmd\":\"confirm\"}\n");
        assert_eq!(
            Request::Open {
                window: Window::Settings
            }
            .encode_line(),
            "{\"cmd\":\"open\",\"window\":\"settings\"}\n"
        );
    }

    #[test]
    fn input_requests_round_trip() {
        let all = [
            Request::Key {
                key: HoldKey::Dictate,
                down: true,
            },
            Request::Key {
                key: HoldKey::Command,
                down: false,
            },
            Request::Toggle,
            Request::Pause,
            Request::Cancel,
            Request::Confirm,
            Request::Open {
                window: Window::Menu,
            },
            Request::Status,
            Request::Warm,
            Request::Unload,
        ];
        for request in all {
            assert_eq!(Request::decode_line(&request.encode_line()), Ok(request));
        }
        assert!(Request::decode_line("{\"cmd\":\"key\",\"key\":\"left\",\"down\":true}").is_err());
        assert!(Request::decode_line("{\"cmd\":\"open\",\"window\":\"hud\"}").is_err());
        assert!(Request::decode_line("{\"cmd\":\"key\",\"key\":\"dictate\"}").is_err());
    }

    #[cfg(not(target_os = "linux"))]
    #[test]
    fn waybar_json_shapes() {
        let value = |line: String| -> serde_json::Value {
            serde_json::from_str(&line).expect("waybar output is JSON")
        };
        let status = Response::status("parakeet-tdt-0.6b-v3-int8".to_string(), None, "warm", 912);
        let warm = value(waybar_json(&Ok(status)));
        assert_eq!(warm["text"], "jisuno warm");
        assert_eq!(warm["class"], "warm");
        assert_eq!(
            warm["tooltip"],
            "Jisuno model: parakeet-tdt-0.6b-v3-int8\nState: warm\nMemory: 912 MB"
        );

        let off = value(waybar_json(&Err(ClientError::NotRunning)));
        assert_eq!(off["text"], "jisuno off");
        assert_eq!(off["class"], "off");
        assert_eq!(off["tooltip"], "Jisuno is not running");

        let failed = value(waybar_json(&Err(ClientError::Failed("boom".to_string()))));
        assert_eq!(failed["class"], "error");
        assert_eq!(failed["tooltip"], "boom");

        let refused = value(waybar_json(&Ok(Response::err("nope"))));
        assert_eq!(refused["class"], "error");
        assert_eq!(refused["tooltip"], "nope");
    }
}
