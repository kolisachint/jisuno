//! Hyprland queries and the process helper every Linux shell-out goes
//! through.
//!
//! * [`run`] / [`run_quiet`]: spawn a program with an optional stdin payload
//!   and a hard timeout. The child is killed when the timeout passes. Used for
//!   `hyprctl`, `wtype`, `wl-copy`, `wl-paste`, `pkill`.
//! * The `parse_*` functions are pure: they take the text `hyprctl` prints and
//!   return typed values. They are unit-tested against sample JSON on every OS.
//!   The sample documents follow Hyprland's `-j` output shape (field names as
//!   Hyprland prints them); they were not captured from a running Hyprland in
//!   this repo, so a field rename upstream shows up as a test or runtime
//!   failure rather than silent drift.
//!
//! Coordinates are Hyprland's: logical pixels, origin at the top-left of the
//! layout, y down.

use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use serde_json::Value;

/// Timeout for a quick `hyprctl` query.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(2);
/// Timeout for input tools (typing a long dictation takes a while).
pub const INPUT_TIMEOUT: Duration = Duration::from_secs(30);

/// Captured result of a finished child.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    pub success: bool,
    pub stdout: Vec<u8>,
    /// Trimmed stderr, for error messages.
    pub stderr: String,
}

impl Output {
    /// Stdout as lossy UTF-8.
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }
}

/// Run `program` with `args`, feeding `stdin` when given, capturing stdout
/// and stderr. Fails when the program cannot start or the timeout passes.
/// A non-zero exit is not an error here; check [`Output::success`].
pub fn run(
    program: &str,
    args: &[&str],
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<Output> {
    let (status, stdout, stderr) = run_inner(program, args, stdin, timeout, true)?;
    Ok(Output {
        success: status.success(),
        stdout,
        stderr: String::from_utf8_lossy(&stderr).trim().to_string(),
    })
}

/// Like [`run`] but stdout and stderr go to /dev/null. Use for programs that
/// fork a background child holding the pipes open (`wl-copy` serves the
/// clipboard from one), where capturing would wait forever for EOF.
pub fn run_quiet(
    program: &str,
    args: &[&str],
    stdin: Option<&[u8]>,
    timeout: Duration,
) -> Result<()> {
    let (status, _, _) = run_inner(program, args, stdin, timeout, false)?;
    if status.success() {
        Ok(())
    } else {
        bail!("{program} exited with {status}")
    }
}

fn run_inner(
    program: &str,
    args: &[&str],
    stdin: Option<&[u8]>,
    timeout: Duration,
    capture: bool,
) -> Result<(std::process::ExitStatus, Vec<u8>, Vec<u8>)> {
    let mut command = Command::new(program);
    command.args(args);
    command.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    });
    if capture {
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
    } else {
        command.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let mut child = command
        .spawn()
        .with_context(|| format!("could not start {program}"))?;

    // Feed stdin on a thread: a child that writes before it reads must not
    // deadlock against us. A child that exits early just closes the pipe.
    if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
        let input = input.to_vec();
        thread::spawn(move || {
            let _ = pipe.write_all(&input);
        });
    }
    let stdout_rx = child.stdout.take().map(reader);
    let stderr_rx = child.stderr.take().map(reader);

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!("{program} timed out after {} s", timeout.as_secs());
                }
                thread::sleep(Duration::from_millis(10));
            }
            Err(error) => return Err(anyhow!("waiting for {program} failed: {error}")),
        }
    };
    let stdout = collect(stdout_rx);
    let stderr = collect(stderr_rx);
    Ok((status, stdout, stderr))
}

/// Drain a pipe on a thread; the result arrives on the channel at EOF.
fn reader<R: Read + Send + 'static>(mut pipe: R) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = tx.send(bytes);
    });
    rx
}

/// Bytes from a reader, bounded in time: a grandchild holding the pipe must
/// not hang the caller after the child itself exited.
fn collect(rx: Option<mpsc::Receiver<Vec<u8>>>) -> Vec<u8> {
    rx.and_then(|rx| rx.recv_timeout(Duration::from_secs(2)).ok())
        .unwrap_or_default()
}

/// True when `program` resolves to a file on `PATH`.
pub fn on_path(program: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path).any(|dir| dir.join(program).is_file())
}

/// One window (a Hyprland "client").
#[derive(Debug, Clone, PartialEq)]
pub struct Client {
    pub address: String,
    pub class: String,
    pub title: String,
    pub pid: i32,
}

/// One output, with geometry in logical pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    pub id: i64,
    pub name: String,
    pub x: f64,
    pub y: f64,
    /// Logical size (physical size divided by scale, rotated by transform).
    pub width: f64,
    pub height: f64,
    /// Reserved edges `[left, top, right, bottom]` (bars, logical px).
    pub reserved: [f64; 4],
    pub focused: bool,
}

/// A `bind` entry from `hyprctl binds -j`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bind {
    pub dispatcher: String,
    pub arg: String,
    pub description: String,
}

/// Pure: parse `hyprctl activewindow -j`. `None` when no window has focus
/// (Hyprland prints an empty object or an empty class then).
pub fn parse_active_window(text: &str) -> Result<Option<Client>> {
    let value: Value = serde_json::from_str(text).context("activewindow JSON")?;
    Ok(parse_client_value(&value).filter(|client| !client.class.is_empty()))
}

/// Pure: parse `hyprctl clients -j`.
pub fn parse_clients(text: &str) -> Result<Vec<Client>> {
    let value: Value = serde_json::from_str(text).context("clients JSON")?;
    let items = value
        .as_array()
        .ok_or_else(|| anyhow!("clients JSON is not an array"))?;
    Ok(items
        .iter()
        .filter_map(parse_client_value)
        .filter(|client| !client.class.is_empty())
        .collect())
}

fn parse_client_value(value: &Value) -> Option<Client> {
    Some(Client {
        address: str_field(value, "address")?,
        class: str_field(value, "class").unwrap_or_default(),
        title: str_field(value, "title").unwrap_or_default(),
        pid: value.get("pid").and_then(Value::as_i64).unwrap_or(-1) as i32,
    })
}

/// Pure: parse `hyprctl monitors -j`. Sizes are converted to logical pixels;
/// odd transforms (90 and 270 degrees) swap width and height.
pub fn parse_monitors(text: &str) -> Result<Vec<Monitor>> {
    let value: Value = serde_json::from_str(text).context("monitors JSON")?;
    let items = value
        .as_array()
        .ok_or_else(|| anyhow!("monitors JSON is not an array"))?;
    Ok(items.iter().filter_map(parse_monitor_value).collect())
}

fn parse_monitor_value(value: &Value) -> Option<Monitor> {
    let scale = num_field(value, "scale")
        .filter(|s| *s > 0.0)
        .unwrap_or(1.0);
    let mut width = num_field(value, "width")? / scale;
    let mut height = num_field(value, "height")? / scale;
    let transform = value.get("transform").and_then(Value::as_i64).unwrap_or(0);
    if transform % 2 == 1 {
        std::mem::swap(&mut width, &mut height);
    }
    let mut reserved = [0.0; 4];
    if let Some(items) = value.get("reserved").and_then(Value::as_array) {
        for (slot, item) in reserved.iter_mut().zip(items) {
            *slot = item.as_f64().unwrap_or(0.0);
        }
    }
    Some(Monitor {
        id: value.get("id").and_then(Value::as_i64).unwrap_or(0),
        name: str_field(value, "name").unwrap_or_default(),
        x: num_field(value, "x").unwrap_or(0.0),
        y: num_field(value, "y").unwrap_or(0.0),
        width,
        height,
        reserved,
        focused: value
            .get("focused")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

/// The focused monitor, or the first one when none reports focus.
pub fn focused_monitor(monitors: &[Monitor]) -> Option<&Monitor> {
    monitors
        .iter()
        .find(|monitor| monitor.focused)
        .or_else(|| monitors.first())
}

/// Pure: parse `hyprctl cursorpos`, which prints `"x, y"`.
pub fn parse_cursorpos(text: &str) -> Option<(f64, f64)> {
    let (x, y) = text.trim().split_once(',')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// Pure: parse `hyprctl binds -j`.
pub fn parse_binds(text: &str) -> Result<Vec<Bind>> {
    let value: Value = serde_json::from_str(text).context("binds JSON")?;
    let items = value
        .as_array()
        .ok_or_else(|| anyhow!("binds JSON is not an array"))?;
    Ok(items
        .iter()
        .map(|item| Bind {
            dispatcher: str_field(item, "dispatcher").unwrap_or_default(),
            arg: str_field(item, "arg").unwrap_or_default(),
            description: str_field(item, "description").unwrap_or_default(),
        })
        .collect())
}

/// True when some bind sends the dictation key to Jisuno.
///
/// Older Hyprland shows what a bind runs (`'/usr/bin/jisuno' ctl
/// dictate-start`). Newer Hyprland hides it, so the binds Jisuno writes carry
/// the command's name as their description, and that counts as well.
pub fn binds_send_dictation(binds: &[Bind]) -> bool {
    binds.iter().any(|bind| {
        (bind.dispatcher == "exec"
            && bind.arg.contains("jisuno")
            && bind.arg.contains(" ctl dictate-start"))
            || bind.description == "voice.dictate"
    })
}

/// The window owned by process `pid` whose title is exactly `title`. Pure.
pub fn find_own_window<'a>(clients: &'a [Client], pid: i32, title: &str) -> Option<&'a Client> {
    clients
        .iter()
        .find(|client| client.pid == pid && client.title == title)
}

/// Focus this process's window titled `title`. A client cannot focus itself
/// on Hyprland, so the request goes to the compositor with the window's
/// address: `focuswindow`, or its Lua form where `hyprland.lua` is in use.
/// Fails when no such window is mapped.
pub fn focus_own_window(pid: i32, title: &str) -> Result<()> {
    let clients = clients()?;
    let client = find_own_window(&clients, pid, title)
        .ok_or_else(|| anyhow!("no window titled {title:?} for pid {pid}"))?;
    let address = format!("address:{}", client.address);
    dispatch(&["focuswindow", &address])
        .or_else(|_| dispatch(&[&format!("hl.dsp.focus({{ window = \"{address}\" }})")]))
}

fn str_field(value: &Value, key: &str) -> Option<String> {
    value.get(key)?.as_str().map(str::to_string)
}

fn num_field(value: &Value, key: &str) -> Option<f64> {
    value.get(key)?.as_f64()
}

/// Run `hyprctl <args>`; fails when hyprctl is missing, times out, or exits
/// non-zero (the message carries hyprctl's stderr).
fn query(args: &[&str]) -> Result<String> {
    let output = run("hyprctl", args, None, QUERY_TIMEOUT)?;
    if !output.success {
        bail!("hyprctl {} failed: {}", args.join(" "), output.stderr);
    }
    Ok(output.stdout_text())
}

/// The focused window, or `None` when nothing has focus.
pub fn active_window() -> Result<Option<Client>> {
    parse_active_window(&query(&["activewindow", "-j"])?)
}

/// Every mapped window.
pub fn clients() -> Result<Vec<Client>> {
    parse_clients(&query(&["clients", "-j"])?)
}

/// Every output.
pub fn monitors() -> Result<Vec<Monitor>> {
    parse_monitors(&query(&["monitors", "-j"])?)
}

/// The global cursor position, in logical pixels.
pub fn cursor_position() -> Result<(f64, f64)> {
    let text = query(&["cursorpos"])?;
    parse_cursorpos(&text).ok_or_else(|| anyhow!("unexpected cursorpos output: {text:?}"))
}

/// Every bind entry.
pub fn binds() -> Result<Vec<Bind>> {
    parse_binds(&query(&["binds", "-j"])?)
}

/// `hyprctl dispatch <args>`. Hyprland answers `ok` on success;
/// anything else is returned as the error.
fn dispatch(args: &[&str]) -> Result<()> {
    let args = [&["dispatch"], args].concat();
    let output = run("hyprctl", &args, None, QUERY_TIMEOUT)?;
    let reply = output.stdout_text();
    if output.success && reply.trim() == "ok" {
        return Ok(());
    }
    let detail = if reply.trim().is_empty() {
        output.stderr
    } else {
        reply.trim().to_string()
    };
    bail!("hyprctl {} failed: {detail}", args.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACTIVE: &str = r#"{
        "address": "0x55d1c2a3b4f0",
        "mapped": true,
        "hidden": false,
        "at": [100, 50],
        "size": [1600, 900],
        "workspace": {"id": 1, "name": "1"},
        "floating": false,
        "monitor": 0,
        "class": "foot",
        "title": "cat",
        "initialClass": "foot",
        "initialTitle": "foot",
        "pid": 12345,
        "xwayland": false,
        "pinned": false,
        "fullscreen": 0,
        "grouped": [],
        "tags": [],
        "swallowing": "0x0",
        "focusHistoryID": 0
    }"#;

    const CLIENTS: &str = r#"[
        {"address": "0x55d1c2a3b4f0", "class": "foot", "title": "cat", "pid": 12345, "monitor": 0, "mapped": true},
        {"address": "0x55d1c2a40000", "class": "firefox", "title": "Docs - Mozilla Firefox", "pid": 22001, "monitor": 1, "mapped": true},
        {"address": "0x55d1c2a41000", "class": "", "title": "", "pid": -1, "monitor": 0, "mapped": false}
    ]"#;

    const MONITORS: &str = r#"[
        {"id": 0, "name": "DP-1", "description": "Dell", "width": 3840, "height": 2160,
         "refreshRate": 60.0, "x": 0, "y": 0, "activeWorkspace": {"id": 1, "name": "1"},
         "reserved": [0, 40, 0, 0], "scale": 1.5, "transform": 0, "focused": true},
        {"id": 1, "name": "HDMI-A-1", "description": "LG", "width": 1920, "height": 1080,
         "refreshRate": 60.0, "x": 2560, "y": 0, "activeWorkspace": {"id": 2, "name": "2"},
         "reserved": [0, 0, 0, 0], "scale": 1.0, "transform": 1, "focused": false}
    ]"#;

    const BINDS: &str = r#"[
        {"locked": false, "mouse": false, "release": false, "repeat": false,
         "modmask": 0, "submap": "", "key": "Alt_R", "keycode": 0,
         "dispatcher": "exec", "arg": "jisuno ctl dictate-start"},
        {"locked": false, "mouse": false, "release": false, "repeat": false,
         "modmask": 64, "submap": "", "key": "P", "keycode": 0,
         "dispatcher": "exec", "arg": "firefox"}
    ]"#;

    #[test]
    fn active_window_parses_focus() {
        let client = parse_active_window(ACTIVE).unwrap().unwrap();
        assert_eq!(client.class, "foot");
        assert_eq!(client.title, "cat");
        assert_eq!(client.pid, 12345);
    }

    #[test]
    fn active_window_without_focus_is_none() {
        assert_eq!(parse_active_window("{}").unwrap(), None);
        let empty = r#"{"address": "0x0", "class": "", "title": "", "pid": -1}"#;
        assert_eq!(parse_active_window(empty).unwrap(), None);
        assert!(parse_active_window("not json").is_err());
    }

    #[test]
    fn clients_skip_unnamed_entries() {
        let clients = parse_clients(CLIENTS).unwrap();
        let classes: Vec<&str> = clients.iter().map(|c| c.class.as_str()).collect();
        assert_eq!(classes, ["foot", "firefox"]);
    }

    #[test]
    fn clients_must_be_an_array() {
        assert!(parse_clients("{}").is_err());
    }

    #[test]
    fn own_window_matches_pid_and_exact_title() {
        let clients = parse_clients(CLIENTS).unwrap();
        // Our Settings window: pid 12345, title "cat" in CLIENTS.
        let own = find_own_window(&clients, 12345, "cat").expect("own window");
        assert_eq!(own.address, "0x55d1c2a3b4f0");
        // Same title under another pid, or the same pid under another title.
        assert!(find_own_window(&clients, 22001, "cat").is_none());
        assert!(find_own_window(&clients, 12345, "Settings").is_none());
        // Titles match exactly, not as a substring.
        assert!(find_own_window(&clients, 12345, "ca").is_none());
    }

    #[test]
    fn monitors_use_logical_size_and_reserved_edges() {
        let monitors = parse_monitors(MONITORS).unwrap();
        let primary = &monitors[0];
        assert_eq!(primary.width, 2560.0);
        assert_eq!(primary.height, 1440.0);
        assert_eq!(primary.reserved, [0.0, 40.0, 0.0, 0.0]);
        assert!(primary.focused);
    }

    #[test]
    fn rotated_monitor_swaps_width_and_height() {
        let monitors = parse_monitors(MONITORS).unwrap();
        let rotated = &monitors[1];
        assert_eq!((rotated.width, rotated.height), (1080.0, 1920.0));
        assert_eq!(rotated.x, 2560.0);
    }

    #[test]
    fn focused_monitor_falls_back_to_first() {
        let monitors = parse_monitors(MONITORS).unwrap();
        assert_eq!(focused_monitor(&monitors).map(|m| m.id), Some(0));
        let mut unfocused = monitors.clone();
        unfocused[0].focused = false;
        assert_eq!(focused_monitor(&unfocused).map(|m| m.id), Some(0));
        assert!(focused_monitor(&[]).is_none());
    }

    #[test]
    fn cursorpos_parses_comma_separated_pair() {
        assert_eq!(parse_cursorpos("640, 360\n"), Some((640.0, 360.0)));
        assert_eq!(parse_cursorpos("-20, 1080"), Some((-20.0, 1080.0)));
        assert_eq!(parse_cursorpos("nope"), None);
    }

    #[test]
    fn only_the_dictation_key_counts() {
        let bind = |dispatcher: &str, arg: &str, description: &str| {
            [Bind {
                dispatcher: dispatcher.into(),
                arg: arg.into(),
                description: description.into(),
            }]
        };
        for (dispatcher, arg, description, expected) in [
            ("exec", "jisuno ctl dictate-start", "", true),
            ("exec", "'/opt/my apps/jisuno' ctl dictate-start", "", true),
            // Hyprland 0.57 hides the command; Omarchy's lua binds have none.
            ("HL.Dispatcher(exec_cmd)", "319", "voice.dictate", true),
            ("__lua", "", "voice.dictate", true),
            ("exec", "'/usr/bin/jisuno' ctl warm", "model.warm", false),
            ("exec", "'/usr/bin/firefox' --new", "", false),
            ("killactive", "jisuno ctl dictate-start", "", false),
            ("__lua", "", "Start dictation (push-to-talk)", false),
        ] {
            assert_eq!(
                binds_send_dictation(&bind(dispatcher, arg, description)),
                expected,
                "{dispatcher} {arg} {description}"
            );
        }
        assert!(binds_send_dictation(&parse_binds(BINDS).unwrap()));
    }

    #[test]
    fn the_description_is_the_command_name() {
        assert_eq!(
            jisuno_logic::keybindings::Command::Dictate.id(),
            "voice.dictate"
        );
    }

    #[test]
    fn run_captures_output_and_enforces_timeout() {
        let out = run(
            "sh",
            &["-c", "printf hi; printf err >&2"],
            None,
            QUERY_TIMEOUT,
        )
        .unwrap();
        assert!(out.success);
        assert_eq!(out.stdout_text(), "hi");
        assert_eq!(out.stderr, "err");

        let echoed = run("cat", &[], Some(b"from stdin"), QUERY_TIMEOUT).unwrap();
        assert_eq!(echoed.stdout_text(), "from stdin");

        let slow = run("sleep", &["5"], None, Duration::from_millis(200));
        assert!(slow.unwrap_err().to_string().contains("timed out"));

        assert!(run("definitely-not-a-program-jisuno", &[], None, QUERY_TIMEOUT).is_err());
    }

    #[test]
    fn run_quiet_reports_exit_status() {
        assert!(run_quiet("true", &[], None, QUERY_TIMEOUT).is_ok());
        assert!(run_quiet("false", &[], None, QUERY_TIMEOUT).is_err());
    }
}
