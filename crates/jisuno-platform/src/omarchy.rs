//! Omarchy: which dictation tool owns the key, and the switch between tools.
//!
//! Omarchy gives Right Alt to one dictation tool at a time and keeps its name
//! in `~/.config/omarchy/defaults/dictation`. `omarchy-dictation-use <name>`
//! changes it (and stops the old tool first), and Omarchy runs a program named
//! `omarchy-dictation-<name>` for the key. The files Jisuno writes for that are
//! in `jisuno::hyprland_setup`. [`install_text_tools`] also works elsewhere.

use std::time::Duration;

use anyhow::{bail, Result};

use crate::hyprctl;

/// The name Jisuno has in Omarchy's dictation switch and plugin list.
pub const TOOL: &str = "jisuno";

/// Switching stops the old tool, which can take a moment.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(10);

/// Whether this Omarchy has the dictation switch.
pub fn has_dictation_switch() -> bool {
    hyprctl::on_path("omarchy-dictation-use")
}

/// The dictation tool Omarchy uses now (`voxtype`), `None` when none is set.
pub fn dictation_tool() -> Option<String> {
    let output = hyprctl::run(
        "omarchy-default-dictation",
        &[],
        None,
        hyprctl::QUERY_TIMEOUT,
    )
    .ok()?;
    let text = output.stdout_text();
    let name = text.lines().next()?.trim();
    (output.success && !name.is_empty()).then(|| name.to_string())
}

/// Make `name` Omarchy's dictation tool.
pub fn use_dictation_tool(name: &str) -> Result<()> {
    run_checked("omarchy-dictation-use", &[name])
}

/// Tell the shell about the bar item's files, then put it in the bar. The
/// place in the bar is the user's from then on.
pub fn enable_bar_item() -> Result<()> {
    run_checked("omarchy-shell", &["shell", "rescanPlugins"])?;
    run_checked("omarchy-plugin-enable", &[TOOL])
}

/// Take the bar item out of the bar.
pub fn disable_bar_item() -> Result<()> {
    run_checked("omarchy-plugin-disable", &[TOOL])
}

/// Whether this Omarchy can load bar plugins.
pub fn has_bar_plugins() -> bool {
    hyprctl::on_path("omarchy-plugin-enable") && hyprctl::on_path("omarchy-shell")
}

fn run_checked(program: &str, args: &[&str]) -> Result<()> {
    let output = hyprctl::run(program, args, None, SWITCH_TIMEOUT)?;
    if output.success {
        return Ok(());
    }
    let detail = if output.stderr.is_empty() {
        output.stdout_text().trim().to_string()
    } else {
        output.stderr
    };
    bail!("{program} failed: {detail}")
}

/// The programs that put text into other windows.
const TEXT_TOOLS: &str = "wtype wl-clipboard";

/// Open a terminal that installs the text tools. The user types the password
/// there; Jisuno never sees it.
pub fn install_text_tools() -> Result<()> {
    if hyprctl::on_path("omarchy-launch-floating-terminal-with-presentation") {
        return spawn(
            "omarchy-launch-floating-terminal-with-presentation",
            &[&format!("omarchy-pkg-add {TEXT_TOOLS}")],
        );
    }
    let install = [
        ("pacman", "pacman -S --needed"),
        ("apt", "apt install"),
        ("dnf", "dnf install"),
        ("zypper", "zypper install"),
    ]
    .into_iter()
    .find(|(program, _)| hyprctl::on_path(program))
    .map(|(_, install)| format!("sudo {install} {TEXT_TOOLS}; read -rp 'Press Enter to close'"));
    let terminal = ["xdg-terminal-exec", "foot", "kitty", "alacritty", "ghostty"]
        .into_iter()
        .find(|program| hyprctl::on_path(program));
    match (install, terminal) {
        (Some(install), Some(terminal)) => spawn(terminal, &["-e", "bash", "-c", &install]),
        _ => bail!("Install wtype and wl-clipboard with your package manager"),
    }
}

/// Start `program` and leave it running.
fn spawn(program: &str, args: &[&str]) -> Result<()> {
    let mut child = std::process::Command::new(program)
        .args(args)
        .stdin(std::process::Stdio::null())
        .spawn()
        .map_err(|e| anyhow::anyhow!("{program} did not start: {e}"))?;
    // Reap it when the user closes the window.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// A tool's name as people write it: `superwhisper` -> `Superwhisper`.
pub fn tool_label(name: &str) -> String {
    name.split('-')
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_read_like_names() {
        assert_eq!(tool_label("superwhisper"), "Superwhisper");
        assert_eq!(tool_label("my-tool"), "My Tool");
        assert_eq!(tool_label(""), "");
    }
}
