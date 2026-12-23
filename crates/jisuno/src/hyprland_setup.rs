//! Linux: getting the dictation key to Jisuno, and giving it back.
//!
//! Wayland has no global key tap, so Hyprland has to run `jisuno ctl …` for
//! the key. Two desktops, two ways:
//!
//! * **Omarchy** gives Right Alt to one dictation tool at a time. [`connect`]
//!   writes the two files Omarchy looks for, makes Jisuno that tool, and adds
//!   the bar item. [`undo`] gives the key back.
//! * **Plain Hyprland** needs one `source` line in `hyprland.conf`. [`connect`]
//!   writes the binds and loads them; the user adds the line, because Jisuno
//!   never edits `hyprland.conf`.
//!
//! The Setup window, Settings, the panel and `jisuno setup hyprland` all run
//! this. The text of the files comes from `jisuno_logic::hyprland`.

use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};
use jisuno_logic::hyprland::{self, BindTarget};
use jisuno_logic::keybindings;
use jisuno_logic::settings::{write_atomic, ConfigDir};
use jisuno_platform::{hyprctl, omarchy};

use crate::saved_state::SavedState;

/// The program Omarchy runs for its dictation key.
const ADAPTER: &str = "omarchy-dictation-jisuno";

/// The bar item, as Omarchy loads it from `~/.config/omarchy/plugins/jisuno/`.
/// `@JISUNO@` stands for the path of this binary.
const BAR_ITEM: [(&str, &str); 2] = [
    (
        "manifest.json",
        include_str!("../omarchy-plugin/manifest.json"),
    ),
    ("Jisuno.qml", include_str!("../omarchy-plugin/Jisuno.qml")),
];

/// Who gets the dictation key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOwner {
    Jisuno,
    /// Another Omarchy dictation tool, by its name on disk.
    Other(String),
    Nobody,
    /// Not Hyprland, so there is nothing to ask.
    Unknown,
}

/// Whether Omarchy's dictation switch decides who has the key.
pub fn on_omarchy() -> bool {
    omarchy::has_dictation_switch() && bind_target() == BindTarget::ShortcutsLua
}

/// Who gets the dictation key now. Runs `hyprctl` and an Omarchy helper, so
/// call it off the UI thread.
pub fn key_owner() -> KeyOwner {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return KeyOwner::Unknown;
    }
    let tool = on_omarchy().then(|| omarchy::dictation_tool().unwrap_or_default());
    owner_from(
        hyprctl::binds().is_ok_and(|binds| hyprctl::binds_send_dictation(&binds)),
        tool,
        hyprctl::on_path(ADAPTER),
        SavedState::load().key_worked_with,
    )
}

/// Pure form of [`key_owner`]. `tool` is Omarchy's chosen dictation tool
/// (empty when none is), `None` without Omarchy.
fn owner_from(
    bound: bool,
    tool: Option<String>,
    adapter: bool,
    worked_with: Option<String>,
) -> KeyOwner {
    if bound || worked_with == Some(tool.clone().unwrap_or_default()) {
        return KeyOwner::Jisuno;
    }
    match tool {
        Some(tool) if tool == omarchy::TOOL && adapter => KeyOwner::Jisuno,
        Some(tool) if !tool.is_empty() && tool != omarchy::TOOL => KeyOwner::Other(tool),
        _ => KeyOwner::Nobody,
    }
}

/// A press reached Jisuno over the socket: remember that the key works, so no
/// later launch asks about it.
pub fn remember_key_works() {
    let tool = if on_omarchy() {
        omarchy::dictation_tool().unwrap_or_default()
    } else {
        String::new()
    };
    SavedState::update(|state| state.key_worked_with = Some(tool));
}

/// Send the dictation key to Jisuno.
pub fn connect() -> Result<()> {
    let binds = write_binds()?;
    if !on_omarchy() {
        // The `source` line loads the file from the next start on; this
        // loads it now.
        if bind_target() == BindTarget::Conf && !conf_is_sourced() {
            let path = binds.display().to_string();
            return hyprctl::run_quiet(
                "hyprctl",
                &["keyword", "source", &path],
                None,
                hyprctl::QUERY_TIMEOUT,
            )
            .context("Hyprland did not load the keys");
        }
        return reload();
    }
    write_adapter()?;
    let old = omarchy::dictation_tool().filter(|tool| tool != omarchy::TOOL);
    omarchy::use_dictation_tool(omarchy::TOOL)?;
    SavedState::update(|state| {
        if old.is_some() {
            state.previous_tool = old;
        }
        state.key_worked_with = None;
    });
    reload()?;
    if omarchy::has_bar_plugins() {
        let is_new = write_bar_item()?;
        if is_new {
            omarchy::enable_bar_item()?;
        }
    }
    Ok(())
}

/// Give the key back to the tool that had it, and take Jisuno's files away.
pub fn undo() -> Result<()> {
    if on_omarchy() {
        match SavedState::load().previous_tool {
            Some(tool) => omarchy::use_dictation_tool(&tool)?,
            None => forget_dictation_tool()?,
        }
        if let Some(dir) = bar_item_dir().filter(|dir| dir.exists()) {
            omarchy::disable_bar_item().ok();
            remove_bar_item(&dir)?;
        }
        remove_generated(&adapter_path()?)?;
    }
    remove_generated(&binds_path()?)?;
    SavedState::update(|state| {
        state.previous_tool = None;
        state.key_worked_with = None;
    });
    reload()
}

/// Bring the files an earlier version wrote up to date, at launch and after
/// `keybindings.json` changes. Files that are not there stay away.
pub fn refresh() -> Result<()> {
    let mut changed = false;
    let binds = binds_path()?;
    if is_ours(&binds) {
        changed |= write_if_changed(&binds, &binds_text(bind_target())?)?;
    }
    let adapter = adapter_path()?;
    if is_ours(&adapter) {
        changed |= write_if_changed(&adapter, &hyprland::omarchy_adapter(&exe()?))?;
    }
    if changed {
        reload()?;
    }
    if bar_item_dir().is_some_and(|dir| dir.exists()) {
        write_bar_item()?;
    }
    Ok(())
}

/// The files Connect writes, as the user reads them (`~/.local/bin/…`).
pub fn files() -> Vec<String> {
    let mut files = vec![adapter_path(), binds_path()];
    if omarchy::has_bar_plugins() {
        files.push(bar_item_dir().context("no home folder"));
    }
    files
        .into_iter()
        .flatten()
        .map(|path| tilde(&path))
        .collect()
}

/// The line that keeps the keys after a restart, for the user's own
/// Hyprland config.
pub fn source_line() -> Result<String> {
    let path = binds_path()?;
    Ok(match bind_target() {
        BindTarget::Conf => hyprland::source_line(Path::new(&tilde(&path))),
        BindTarget::ShortcutsLua => format!("dofile(\"{}\")", path.display()),
    })
}

/// Which file holds the binds here. A sourced `jisuno.conf` wins; otherwise
/// Omarchy's lua layout loads `shortcuts.lua` itself.
fn bind_target() -> BindTarget {
    let lua_exists = hypr_dir().is_some_and(|dir| dir.join("hyprland.lua").exists());
    let omarchy_env = std::env::var_os("OMARCHY_PATH").is_some_and(|v| !v.is_empty());
    hyprland::select_target(conf_is_sourced(), lua_exists, omarchy_env)
}

/// How to tell the running Hyprland about a bind. It reads `hyprland.lua` when
/// there is one, whatever else sources the binds.
pub fn hyprctl_target() -> BindTarget {
    if hypr_dir().is_some_and(|dir| dir.join("hyprland.lua").exists()) {
        BindTarget::ShortcutsLua
    } else {
        BindTarget::Conf
    }
}

fn conf_is_sourced() -> bool {
    hypr_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join("hyprland.conf")).ok())
        .is_some_and(|text| hyprland::conf_sources_jisuno(&text))
}

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

fn home() -> Option<PathBuf> {
    env_dir("HOME")
}

fn config_home() -> Option<PathBuf> {
    env_dir("XDG_CONFIG_HOME").or_else(|| home().map(|home| home.join(".config")))
}

fn hypr_dir() -> Option<PathBuf> {
    config_home().map(|dir| dir.join("hypr"))
}

fn bar_item_dir() -> Option<PathBuf> {
    config_home().map(|dir| dir.join("omarchy/plugins").join(omarchy::TOOL))
}

fn adapter_path() -> Result<PathBuf> {
    home()
        .map(|home| home.join(".local/bin").join(ADAPTER))
        .context("HOME is not set")
}

fn binds_path() -> Result<PathBuf> {
    let (xdg, home) = (env_dir("XDG_CONFIG_HOME"), home());
    match bind_target() {
        BindTarget::Conf => hyprland::conf_path(xdg.as_deref(), home.as_deref()),
        BindTarget::ShortcutsLua => hyprland::shortcuts_lua_path(xdg.as_deref(), home.as_deref()),
    }
    .context("neither HOME nor XDG_CONFIG_HOME is set")
}

fn tilde(path: &Path) -> String {
    hyprland::tilde_path(path, home().as_deref())
        .display()
        .to_string()
}

/// The binds run this binary by its full path: Hyprland's `exec` promises no
/// `PATH`.
fn exe() -> Result<PathBuf> {
    jisuno_platform::program::path().context("finding the jisuno binary")
}

/// The binds from `keybindings.json`, or the defaults while it does not exist.
fn binds_text(target: BindTarget) -> Result<String> {
    let bindings = match std::fs::read_to_string(ConfigDir::resolve()?.keybindings_path()) {
        Ok(text) => keybindings::parse(&text).map_err(|errors| {
            let lines: Vec<String> = errors
                .iter()
                .map(|d| format!("line {}: {}", d.line, d.message))
                .collect();
            anyhow!("keybindings.json has a mistake: {}", lines.join("; "))
        })?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => keybindings::defaults(),
        Err(e) => return Err(e).context("reading keybindings.json"),
    };
    match target {
        BindTarget::Conf => hyprland::generate(&bindings, &exe()?),
        BindTarget::ShortcutsLua => hyprland::generate_shortcuts_lua(&bindings, &exe()?),
    }
}

fn write_binds() -> Result<PathBuf> {
    let path = binds_path()?;
    write_if_changed(&path, &binds_text(bind_target())?)?;
    Ok(path)
}

fn write_adapter() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let path = adapter_path()?;
    write_if_changed(&path, &hyprland::omarchy_adapter(&exe()?))?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))
        .with_context(|| format!("making {} runnable", path.display()))
}

/// Write the bar item; true when it was not there before.
fn write_bar_item() -> Result<bool> {
    let dir = bar_item_dir().context("neither HOME nor XDG_CONFIG_HOME is set")?;
    let is_new = !dir.exists();
    let exe = exe()?;
    let exe = exe.to_str().context("the path of jisuno is not text")?;
    for (name, text) in BAR_ITEM {
        write_if_changed(&dir.join(name), &with_program(text, exe))?;
    }
    Ok(is_new)
}

/// `text` with the path of jisuno in it, escaped for a QML string.
fn with_program(text: &str, exe: &str) -> String {
    text.replace("@JISUNO@", &exe.replace('\\', r"\\").replace('"', "\\\""))
}

/// Remove only the files Jisuno put there; the folder goes when it is empty.
fn remove_bar_item(dir: &Path) -> Result<()> {
    for (name, _) in BAR_ITEM {
        remove_if_there(&dir.join(name))?;
    }
    std::fs::remove_dir(dir).ok();
    Ok(())
}

/// Nobody had the key before: clear Omarchy's choice again.
fn forget_dictation_tool() -> Result<()> {
    let path = config_home()
        .context("neither HOME nor XDG_CONFIG_HOME is set")?
        .join("omarchy/defaults/dictation");
    let ours = std::fs::read_to_string(&path).is_ok_and(|text| text.trim() == omarchy::TOOL);
    if ours {
        remove_if_there(&path)?;
    }
    Ok(())
}

fn is_ours(path: &Path) -> bool {
    std::fs::read_to_string(path).is_ok_and(|text| hyprland::is_generated(&text))
}

fn remove_generated(path: &Path) -> Result<()> {
    if is_ours(path) {
        remove_if_there(path)?;
    }
    Ok(())
}

fn remove_if_there(path: &Path) -> Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("removing {}", path.display()))
        }
        _ => Ok(()),
    }
}

/// True when the file changed.
fn write_if_changed(path: &Path, text: &str) -> Result<bool> {
    if std::fs::read_to_string(path).is_ok_and(|old| old == text) {
        return Ok(false);
    }
    write_atomic(path, text)?;
    Ok(true)
}

/// Make Hyprland read its files again; nothing to do when it is not running.
fn reload() -> Result<()> {
    if std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE").is_none() {
        return Ok(());
    }
    hyprctl::run_quiet("hyprctl", &["reload"], None, hyprctl::QUERY_TIMEOUT)
        .context("Hyprland did not reload")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owner(bound: bool, tool: Option<&str>, adapter: bool, worked: Option<&str>) -> KeyOwner {
        owner_from(
            bound,
            tool.map(String::from),
            adapter,
            worked.map(String::from),
        )
    }

    #[test]
    fn the_bar_item_runs_this_binary() {
        let [_, (_, qml)] = BAR_ITEM;
        let text = with_program(qml, r#"/home/me/my "tools"/jisuno"#);
        assert!(text.contains(r#"program: "/home/me/my \"tools\"/jisuno""#));
        assert!(!text.contains("@JISUNO@"));
    }

    #[test]
    fn a_working_key_is_never_asked_about() {
        assert_eq!(owner(true, None, false, None), KeyOwner::Jisuno);
        // Omarchy's own key runs the adapter: Hyprland does not show that.
        assert_eq!(owner(false, Some("jisuno"), true, None), KeyOwner::Jisuno);
        // Hyprland hides a hand-written bind, but a press came through.
        assert_eq!(owner(false, None, false, Some("")), KeyOwner::Jisuno);
        assert_eq!(
            owner(false, Some("voxtype"), false, Some("voxtype")),
            KeyOwner::Jisuno
        );
    }

    #[test]
    fn another_tool_has_the_key_after_a_switch() {
        assert_eq!(
            owner(false, Some("superwhisper"), true, Some("jisuno")),
            KeyOwner::Other("superwhisper".into())
        );
    }

    #[test]
    fn nobody_has_the_key_yet() {
        assert_eq!(owner(false, None, false, None), KeyOwner::Nobody);
        assert_eq!(owner(false, Some(""), false, None), KeyOwner::Nobody);
        // Jisuno is chosen, but the program Omarchy runs for it is missing.
        assert_eq!(owner(false, Some("jisuno"), false, None), KeyOwner::Nobody);
    }
}
