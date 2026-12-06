//! Hyprland (Wayland) bindings generated from `keybindings.json`.
//!
//! Wayland has no global key tap, so on Linux the compositor owns the keys.
//! `jisuno setup hyprland` writes [`generate`]'s output to
//! `~/.config/hypr/jisuno.conf`; the user adds `source = …` to `hyprland.conf`
//! (Jisuno never edits that file). On Omarchy's lua layout (`hyprland.lua`,
//! no `hyprland.conf`) it writes [`generate_shortcuts_lua`]'s output to
//! `~/.config/jisuno/shortcuts.lua` instead, which Omarchy loads itself when
//! jisuno is the default dictation backend. Each bind runs `jisuno ctl
//! <action>`, a client that sends one line to the app's control socket.
//!
//! Bindings with a `when` (for example Esc while listening) are not written
//! to either file. The app adds them at session start with [`session_bind_argv`]
//! and removes them with [`session_unbind_argv`].

use std::path::{Path, PathBuf};

use anyhow::{bail, Result};

use crate::keybindings::{Binding, Command, HoldSide, Key, Keybindings, Modifier, Platform};

/// Press or release edge of a key, for hold bindings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Press,
    Release,
}

/// The `jisuno ctl` action (argument after `jisuno ctl`) for a command and
/// edge. `None` when the command has no action on that edge: a toggle has no
/// release, and hold commands other than dictate/command have no release.
pub fn ctl_action(command: Command, edge: Edge) -> Option<&'static str> {
    match (command, edge) {
        (Command::Dictate, Edge::Press) => Some("dictate-start"),
        (Command::Dictate, Edge::Release) => Some("dictate-stop"),
        (Command::VoiceCommand, Edge::Press) => Some("command-start"),
        (Command::VoiceCommand, Edge::Release) => Some("command-stop"),
        (Command::HandsFreeToggle, Edge::Press) => Some("toggle"),
        (Command::Pause, Edge::Press) => Some("pause"),
        (Command::Cancel, Edge::Press) => Some("cancel"),
        (Command::Confirm, Edge::Press) => Some("confirm"),
        (Command::Settings, Edge::Press) => Some("settings"),
        (Command::Menu, Edge::Press) => Some("menu"),
        (Command::Warm, Edge::Press) => Some("warm"),
        (Command::Unload, Edge::Press) => Some("unload"),
        _ => None,
    }
}

/// Hyprland keysym for a hold side (`Alt_R` for Right Option).
fn hold_keysym(side: HoldSide) -> &'static str {
    match side {
        HoldSide::RightCtrl => "Control_R",
        HoldSide::RightOption => "Alt_R",
        HoldSide::RightShift => "Shift_R",
        HoldSide::RightCmd => "Super_R",
    }
}

/// Modifier name of a hold key (`ALT` for Right Option). Hyprland's release
/// bind of a modifier key needs that modifier in the MODS field, e.g.
/// `bindr = ALT, Alt_R, …` (Hyprland docs: `bindr = SUPER, Super_L, …`).
fn hold_mod(side: HoldSide) -> &'static str {
    match side {
        HoldSide::RightCtrl => "CTRL",
        HoldSide::RightOption => "ALT",
        HoldSide::RightShift => "SHIFT",
        HoldSide::RightCmd => "SUPER",
    }
}

/// Hyprland modifier name (`CTRL`, `ALT`, `SHIFT`, `SUPER`).
fn mod_name(modifier: Modifier) -> &'static str {
    match modifier {
        Modifier::Ctrl => "CTRL",
        Modifier::Opt => "ALT",
        Modifier::Shift => "SHIFT",
        Modifier::Cmd => "SUPER",
    }
}

/// xkb keysym for a key token from the file grammar (`w`, `space`, `,`, `f5`).
fn key_keysym(token: &str) -> String {
    let named = match token {
        "," => "comma",
        "." => "period",
        "/" => "slash",
        ";" => "semicolon",
        "'" => "apostrophe",
        "[" => "bracketleft",
        "]" => "bracketright",
        "-" => "minus",
        "=" => "equal",
        "space" => "space",
        "escape" => "Escape",
        "return" => "Return",
        "tab" => "Tab",
        "delete" => "Delete",
        other => {
            if let Some(n) = other.strip_prefix('f') {
                if n.parse::<u8>().is_ok() {
                    return format!("F{n}");
                }
            }
            return other.to_string();
        }
    };
    named.to_string()
}

/// Modifier mask and key for a binding's key (`("CTRL ALT", "w")`, `("", "Alt_R")`).
fn mods_and_key(key: &Key) -> (String, String) {
    match key {
        Key::Hold(side) => (String::new(), hold_keysym(*side).to_string()),
        Key::Chord { modifiers, key } => {
            let mods: Vec<&str> = modifiers.iter().map(|m| mod_name(*m)).collect();
            (mods.join(" "), key_keysym(key))
        }
    }
}

/// Single-quote `arg` for the POSIX shell Hyprland runs `exec` through. Same
/// rule as `jisuno_platform::hyprctl::shell_quote` (this crate cannot depend on
/// the platform crate).
fn shell_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "'\\''"))
}

/// The command an `exec` bind runs: `'<exe>' ctl <action>`. `exe` is the
/// absolute path of the running binary, so the bind works without `PATH`. The
/// path is always single-quoted. A path with `#` (a comment in jisuno.conf),
/// `,` (the bind field separator) or a newline is rejected.
fn exec_command(exe: &Path, action: &str) -> Result<String> {
    let exe = exe.display().to_string();
    if let Some(bad) = exe.chars().find(|c| matches!(c, '#' | ',' | '\n' | '\r')) {
        bail!(
            "the jisuno binary path {exe:?} contains {bad:?}, which a Hyprland bind cannot hold; \
             install or run jisuno from a path without # , or line breaks"
        );
    }
    Ok(format!("{} ctl {action}", shell_quote(&exe)))
}

/// `exec` line of a config-file bind: `exec, '<exe>' ctl <action>`.
fn exec_line(exe: &Path, action: &str) -> Result<String> {
    Ok(format!("exec, {}", exec_command(exe, action)?))
}

/// Generate `~/.config/hypr/jisuno.conf` from `bindings`. `exe` is the
/// absolute path of the `jisuno` binary the binds run. Fails when `exe` cannot
/// be written into a bind (see [`exec_command`]).
///
/// Global bindings only. A hold binding emits `bind` on press and `bindr` on
/// release (dictate and command). A chord emits `bind`. A hold or chord with a
/// command that has no press action is skipped with a comment.
pub fn generate(bindings: &Keybindings, exe: &Path) -> Result<String> {
    let mut out = String::new();
    out.push_str(
        "# Generated by `jisuno setup hyprland` from keybindings.json. Overwritten on each run.\n",
    );
    out.push_str("# Add to hyprland.conf:  source = ~/.config/hypr/jisuno.conf\n");

    let mut session = Vec::new();
    for binding in &bindings.bindings {
        let label = binding.key.display_on(Platform::Linux);
        if let Some(when) = binding.when {
            session.push(format!(
                "# {} ({label}, when {}) -> jisuno ctl {}",
                binding.command.id(),
                when.as_str(),
                ctl_action(binding.command, Edge::Press).unwrap_or("-"),
            ));
            continue;
        }
        out.push('\n');
        out.push_str(&format!("# {} ({label})\n", binding.command.id()));
        if let Some(line) = global_lines(binding, exe)? {
            out.push_str(&line);
        } else {
            out.push_str(&format!(
                "# skipped: {} has no hands-free action on a chord; hold it instead\n",
                binding.command.id()
            ));
        }
    }

    if !session.is_empty() {
        out.push_str("\n# Bound by jisuno only while its context is active (not in this file):\n");
        for line in session {
            out.push_str(&line);
            out.push('\n');
        }
    }
    Ok(out)
}

/// The `bindd`/`bindr` lines for one global binding, or `None` when the
/// command cannot run from a press or release edge.
///
/// Press binds carry the command id as their description (`bindd`). Hyprland
/// 0.57+ does not report the `exec` text in `hyprctl binds -j`, so the Hotkeys
/// check finds the binds by that description. Release edges stay `bindr`.
fn global_lines(binding: &Binding, exe: &Path) -> Result<Option<String>> {
    let (mods, key) = mods_and_key(&binding.key);
    let id = binding.command.id();
    if binding.hold {
        let Key::Hold(side) = binding.key else {
            return Ok(None);
        };
        let Some(press) = ctl_action(binding.command, Edge::Press) else {
            return Ok(None);
        };
        let mut out = format!("bindd = {mods}, {key}, {id}, {}\n", exec_line(exe, press)?);
        if let Some(release) = ctl_action(binding.command, Edge::Release) {
            out.push_str(&format!(
                "bindr = {}, {key}, {}\n",
                hold_mod(side),
                exec_line(exe, release)?
            ));
        }
        Ok(Some(out))
    } else {
        // Dictate and command need a hold: a chord press would leave the mic open.
        if matches!(binding.command, Command::Dictate | Command::VoiceCommand) {
            return Ok(None);
        }
        let Some(press) = ctl_action(binding.command, Edge::Press) else {
            return Ok(None);
        };
        Ok(Some(format!(
            "bindd = {mods}, {key}, {id}, {}\n",
            exec_line(exe, press)?
        )))
    }
}

/// `hyprctl` arguments that bind a `when` binding for the session. `Ok(None)`
/// when the command has no ctl action; `Err` when `exe` cannot go into a bind.
///
/// Example for Esc while listening: `["keyword", "bind", ",Escape,exec,'/usr/bin/jisuno' ctl cancel"]`.
pub fn session_bind_argv(binding: &Binding, exe: &Path) -> Result<Option<Vec<String>>> {
    let Some(action) = ctl_action(binding.command, Edge::Press) else {
        return Ok(None);
    };
    let (mods, key) = mods_and_key(&binding.key);
    Ok(Some(vec![
        "keyword".to_string(),
        "bind".to_string(),
        format!("{mods},{key},exec,{}", exec_command(exe, action)?),
    ]))
}

/// `hyprctl` arguments that remove a session bind. Example for Esc:
/// `["keyword", "unbind", ",Escape"]`.
///
/// `hyprctl keyword unbind` removes every bind on that key and modifier mask,
/// not only jisuno's: a bind the user has on the same key is removed too. Once
/// the first session has ended, re-add the user's binds, for example with
/// `hyprctl reload` (which re-reads hyprland.conf).
pub fn session_unbind_argv(binding: &Binding) -> Vec<String> {
    let (mods, key) = mods_and_key(&binding.key);
    vec![
        "keyword".to_string(),
        "unbind".to_string(),
        format!("{mods},{key}"),
    ]
}

/// `path` with a leading `home` replaced by `~`, for the source line.
pub fn tilde_path(path: &Path, home: Option<&Path>) -> PathBuf {
    match home.and_then(|h| path.strip_prefix(h).ok()) {
        Some(rest) if home.is_some_and(|h| !h.as_os_str().is_empty()) => Path::new("~").join(rest),
        _ => path.to_path_buf(),
    }
}

/// The `source` line the user adds to `hyprland.conf`.
pub fn source_line(conf_path: &Path) -> String {
    format!("source = {}", conf_path.display())
}

/// Where `jisuno setup hyprland` writes the file: `$XDG_CONFIG_HOME/hypr/jisuno.conf`,
/// else `$HOME/.config/hypr/jisuno.conf`. Empty values count as unset.
pub fn conf_path(xdg_config_home: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let base = match xdg_config_home.filter(|p| !p.as_os_str().is_empty()) {
        Some(xdg) => xdg.to_path_buf(),
        None => home.filter(|p| !p.as_os_str().is_empty())?.join(".config"),
    };
    Some(base.join("hypr").join("jisuno.conf"))
}

/// The bindings file `setup hyprland` writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindTarget {
    /// Stock Hyprland: `~/.config/hypr/jisuno.conf`, sourced from `hyprland.conf`.
    Conf,
    /// Omarchy's lua layout: `~/.config/jisuno/shortcuts.lua`, which Omarchy
    /// loads itself when jisuno is the default dictation backend.
    ShortcutsLua,
}

impl BindTarget {
    /// The file the other target writes. Switching outputs leaves that file
    /// live (Hyprland still loads it), so the caller warns about it instead
    /// of deleting what may hold the user's own binds.
    pub fn other_path<'a>(&self, conf: &'a Path, shortcuts_lua: &'a Path) -> &'a Path {
        match self {
            BindTarget::Conf => shortcuts_lua,
            BindTarget::ShortcutsLua => conf,
        }
    }
}

/// Pick the bindings file for a Hyprland config dir. Stock Hyprland gets
/// the sourced `.conf` whenever `hyprland.conf` wires it in
/// (`conf_sourced`); Omarchy's lua layout (`hyprland.lua`, no `hyprland.conf`
/// sourcing the file) gets the backend `shortcuts.lua` Omarchy loads
/// itself. A stray unsourced `.conf` (written by an earlier `setup` run,
/// never sourced) does not pin the `.conf` output. `omarchy_env` is whether
/// `OMARCHY_PATH` is set, so an Omarchy session without the lua file on
/// disk still counts.
pub fn select_target(conf_sourced: bool, lua_exists: bool, omarchy_env: bool) -> BindTarget {
    if conf_sourced {
        BindTarget::Conf
    } else if lua_exists || omarchy_env {
        BindTarget::ShortcutsLua
    } else {
        BindTarget::Conf
    }
}

/// Whether `hyprland.conf` sources the generated file: any non-comment line
/// with `jisuno.conf` as a filename (a boundary on both sides, so
/// `~/jisuno.conf.bak` or `xjisuno.conf` do not count). Pure over the file
/// text for testability.
pub fn conf_sources_jisuno(hyprland_conf_text: &str) -> bool {
    hyprland_conf_text.lines().any(|line| {
        let line = line.trim();
        if line.starts_with('#') {
            return false;
        }
        line.match_indices("jisuno.conf").any(|(start, _)| {
            let before_ok = line[..start]
                .chars()
                .next_back()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')));
            let after_ok = line[start + "jisuno.conf".len()..]
                .chars()
                .next()
                .is_none_or(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '/' | '\\'));
            before_ok && after_ok
        })
    })
}

/// Where `setup hyprland` writes on Omarchy: `$XDG_CONFIG_HOME/jisuno/shortcuts.lua`,
/// else `$HOME/.config/jisuno/shortcuts.lua`. Empty values count as unset.
pub fn shortcuts_lua_path(xdg_config_home: Option<&Path>, home: Option<&Path>) -> Option<PathBuf> {
    let base = match xdg_config_home.filter(|p| !p.as_os_str().is_empty()) {
        Some(xdg) => xdg.to_path_buf(),
        None => home.filter(|p| !p.as_os_str().is_empty())?.join(".config"),
    };
    Some(base.join("jisuno").join("shortcuts.lua"))
}

/// Double-quoted Lua string holding `value`. Rejects what a one-line Lua
/// string literal cannot carry; mirrors [`exec_command`]'s validation.
fn lua_quote(value: &str) -> Result<String> {
    if value.chars().any(|c| matches!(c, '"' | '\\' | '\n' | '\r')) {
        bail!(
            "value {value:?} cannot appear in generated Lua; install or run jisuno from a path without quotes, backslashes or line breaks"
        );
    }
    Ok(format!("\"{value}\""))
}

/// Modifiers in canonical order (ctrl, option, shift, cmd), the order both
/// the `o.bind` spelling and the compact id use so the two agree.
fn sorted_mods(modifiers: &[Modifier]) -> Vec<Modifier> {
    let mut mods = modifiers.to_vec();
    mods.sort_by_key(|m| match m {
        Modifier::Ctrl => 0,
        Modifier::Opt => 1,
        Modifier::Shift => 2,
        Modifier::Cmd => 3,
    });
    mods
}

/// `o.bind` key for a binding (`ALT + Alt_R`, `CTRL + ALT + W`): Omarchy
/// modifiers joined with ` + ` and the xkb keysym, the spelling Omarchy's
/// own dictation binds use (`default/hypr/bindings/dictation.lua`). Chords
/// are upper-cased throughout: Omarchy ships `SPACE` and `R`, and Hyprland
/// matches keysyms case-insensitively.
fn omarchy_keys(binding: &Binding) -> String {
    match &binding.key {
        Key::Hold(side) => format!("{} + {}", hold_mod(*side), hold_keysym(*side)),
        Key::Chord { modifiers, key } => {
            let mut parts: Vec<String> = sorted_mods(modifiers)
                .iter()
                .map(|m| mod_name(*m).to_string())
                .collect();
            parts.push(key_keysym(key).to_ascii_uppercase());
            parts.join(" + ")
        }
    }
}

/// Compact key id for a binding (`ALT+ALT_R`): upper case, no spaces,
/// canonical modifier order, key last. Matches the normalization backends
/// use against `o.dictation_keys` (see Superwhisper's `shortcuts.lua`).
fn omarchy_compact_id(binding: &Binding) -> String {
    match &binding.key {
        Key::Hold(side) => format!(
            "{}+{}",
            hold_mod(*side),
            hold_keysym(*side).to_ascii_uppercase()
        ),
        Key::Chord { modifiers, key } => {
            let mut parts: Vec<String> = sorted_mods(modifiers)
                .iter()
                .map(|m| mod_name(*m).to_string())
                .collect();
            parts.push(key_keysym(key).to_ascii_uppercase());
            parts.join("+")
        }
    }
}

/// The `o.bind` dispatcher for a press or release edge: the bare command,
/// the way Omarchy's own dictation binds pass `omarchy-dictation toggle`.
/// The binary path is single-quoted; the session has no `PATH` guarantee.
/// Rejects what the Lua string cannot hold (see [`lua_quote`]).
fn omarchy_command(exe: &Path, action: &str) -> Result<String> {
    let exe = exe.display().to_string();
    if exe.chars().any(|c| matches!(c, '"' | '\\' | '\n' | '\r')) {
        bail!(
            "the jisuno binary path {exe:?} cannot appear in generated Lua; install or run jisuno from a path without quotes, backslashes or line breaks"
        );
    }
    Ok(format!("{} ctl {action}", shell_quote(&exe)))
}

/// Generate `~/.config/jisuno/shortcuts.lua` from `bindings` for Omarchy.
/// `exe` is the absolute path of the `jisuno` binary the binds run. Fails
/// when `exe` cannot go into a bind (see [`omarchy_command`]).
///
/// Each global binding becomes an `o.bind` (chords) or `o.bind_hold`
/// (holds), the same calls Omarchy's own dictation binds use. A hold first
/// takes over Omarchy's dictation key when it owns that key, so press and
/// release both reach the app instead of firing the previous backend too.
/// Bindings with a `when` stay runtime-only (see [`session_bind_argv`]).
pub fn generate_shortcuts_lua(bindings: &Keybindings, exe: &Path) -> Result<String> {
    let mut out = String::new();
    out.push_str(
        "-- Generated by `jisuno setup hyprland` from keybindings.json. Overwritten on each run.\n",
    );
    out.push_str("-- Omarchy loads this file when jisuno is the default dictation backend.\n");
    // No package.loaded guard: Omarchy loads backend files with dofile (see
    // dictation-backend.lua), which bypasses package.loaded, and this file
    // has no load-time side effects besides binds — a reload re-executes it
    // and just re-registers the same binds. A guard would turn setup+reload
    // into a silent no-op (bootstrap.lua only evicts require-loaded modules).
    out.push_str(
        "\n-- Normalize an Omarchy key spelling (upper case, no spaces, modifiers\n\
         -- sorted, key last) to compare against `o.dictation_keys`.\n\
         local function jisuno_chord_id(chord)\n\
         \x20\x20local parts = {}\n\
         \x20\x20for part in chord:gmatch(\"[^+]+\") do parts[#parts + 1] = part:gsub(\"%s\", \"\"):upper() end\n\
         \x20\x20local key = table.remove(parts)\n\
         \x20\x20table.sort(parts)\n\
         \x20\x20parts[#parts + 1] = key\n\
         \x20\x20return table.concat(parts, \"+\")\n\
         end\n",
    );

    for binding in &bindings.bindings {
        let label = binding.key.display_on(Platform::Linux);
        if let Some(when) = binding.when {
            out.push_str(&format!(
                "\n-- {} ({label}, when {}) is added at runtime while the session is active\n",
                binding.command.id(),
                when.as_str(),
            ));
            continue;
        }
        out.push_str(&format!("\n-- {} ({label})\n", binding.command.id()));
        if let Some(lines) = shortcuts_lua_lines(binding, exe)? {
            out.push_str(&lines);
        } else {
            out.push_str(&format!(
                "-- skipped: {} has no hands-free action on a chord; hold it instead\n",
                binding.command.id()
            ));
        }
    }
    Ok(out)
}

/// The `o.bind` / `o.bind_hold` lines for one sessionless binding, or `None`
/// when the command cannot run from a press or release edge (mirrors the
/// `.conf` generator's skips).
fn shortcuts_lua_lines(binding: &Binding, exe: &Path) -> Result<Option<String>> {
    if binding.hold && !matches!(binding.key, Key::Hold(_)) {
        return Ok(None);
    }
    // Dictate and command need a hold: a chord press would leave the mic open.
    if !binding.hold && matches!(binding.command, Command::Dictate | Command::VoiceCommand) {
        return Ok(None);
    }
    let Some(press) = ctl_action(binding.command, Edge::Press) else {
        return Ok(None);
    };
    let press_cmd = lua_quote(&omarchy_command(exe, press)?)?;
    let mut out = String::new();
    if binding.hold {
        let id = omarchy_compact_id(binding);
        // Omarchy's own push-to-talk owns Right Alt on releases without
        // `o.dictation_keys`. Clear the key BEFORE registering ours: `unbind`
        // removes every bind on the key, including ones already registered.
        // Scoped to the legacy key only; the registry loop above covers
        // newer Omarchy releases.
        if id == "ALT+ALT_R" {
            out.push_str("-- Right Alt still starts Omarchy's previous dictation\n");
            out.push_str("-- path here; clear it before registering ours.\n");
            out.push_str("if type(hl) == \"table\" and type(hl.unbind) == \"function\" then\n");
            out.push_str(&format!(
                "  pcall(hl.unbind, \"{}\")\nend\n",
                omarchy_keys(binding),
            ));
        }
        out.push_str("-- Take over Omarchy's dictation key when it owns this one,\n");
        out.push_str("-- so press and release reach the app instead of firing both.\n");
        out.push_str("if type(o) == \"table\" and type(o.dictation_keys) == \"table\" then\n");
        // `pairs`: Superwhisper treats `o.dictation_keys` as a map, so
        // iterate it as one. Stock Omarchy never populates the table, which
        // keeps this guarded block inert there.
        out.push_str("  for keys in pairs(o.dictation_keys) do\n");
        out.push_str(&format!(
            "    if jisuno_chord_id(keys) == \"{id}\" then hl.unbind(keys) o.dictation_keys[keys] = nil end\n"
        ));
        out.push_str("  end\nend\n");
        if let Some(release) = ctl_action(binding.command, Edge::Release) {
            let release_cmd = lua_quote(&omarchy_command(exe, release)?)?;
            out.push_str(&format!(
                "o.bind_hold(\"{}\", \"{}\", {press_cmd}, \"{} (release)\", {release_cmd}, {{ ignore_mods = true }})\n",
                omarchy_keys(binding),
                binding.command.id(),
                binding.command.id(),
            ));
        } else {
            // No release action: a press-only bind, mirroring the `.conf`
            // output's lone `bind`.
            out.push_str(&format!(
                "o.bind(\"{}\", \"{}\", {press_cmd})\n",
                omarchy_keys(binding),
                binding.command.id(),
            ));
        }
    } else {
        out.push_str(&format!(
            "o.bind(\"{}\", \"{}\", {press_cmd})\n",
            omarchy_keys(binding),
            binding.command.id(),
        ));
    }
    Ok(Some(out))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keybindings;

    const EXE: &str = "/usr/bin/jisuno";

    fn defaults_conf() -> String {
        generate(&keybindings::defaults(), Path::new(EXE)).expect("generates")
    }

    #[test]
    fn default_config_matches_expected_text() {
        let expected = "\
# Generated by `jisuno setup hyprland` from keybindings.json. Overwritten on each run.
# Add to hyprland.conf:  source = ~/.config/hypr/jisuno.conf

# voice.dictate (Right Alt)
bindd = , Alt_R, voice.dictate, exec, '/usr/bin/jisuno' ctl dictate-start
bindr = ALT, Alt_R, exec, '/usr/bin/jisuno' ctl dictate-stop

# voice.command (Right Super)
bindd = , Super_R, voice.command, exec, '/usr/bin/jisuno' ctl command-start
bindr = SUPER, Super_R, exec, '/usr/bin/jisuno' ctl command-stop

# model.warm (Ctrl+Alt+W)
bindd = CTRL ALT, w, model.warm, exec, '/usr/bin/jisuno' ctl warm

# voice.hands_free_toggle (Ctrl+Alt+Space)
bindd = CTRL ALT, space, voice.hands_free_toggle, exec, '/usr/bin/jisuno' ctl toggle

# jisuno.settings (Ctrl+Alt+,)
bindd = CTRL ALT, comma, jisuno.settings, exec, '/usr/bin/jisuno' ctl settings

# Bound by jisuno only while its context is active (not in this file):
# voice.cancel (Esc, when listening) -> jisuno ctl cancel
# voice.cancel (Esc, when confirming) -> jisuno ctl cancel
# voice.confirm (Return, when confirming) -> jisuno ctl confirm
# voice.pause (Ctrl+Alt+P, when listening) -> jisuno ctl pause
";
        assert_eq!(defaults_conf(), expected);
    }

    #[test]
    fn hold_emits_bindd_and_bindr_and_chord_emits_bindd_only() {
        let conf = defaults_conf();
        assert!(conf.contains(
            "bindd = , Alt_R, voice.dictate, exec, '/usr/bin/jisuno' ctl dictate-start\n"
        ));
        assert!(conf.contains("bindr = ALT, Alt_R, exec, '/usr/bin/jisuno' ctl dictate-stop\n"));
        assert!(conf.contains("bindr = SUPER, Super_R, exec, '/usr/bin/jisuno' ctl command-stop\n"));
        assert!(
            conf.contains("bindd = CTRL ALT, w, model.warm, exec, '/usr/bin/jisuno' ctl warm\n")
        );
        assert!(!conf.contains("bindr = CTRL ALT"));
    }

    #[test]
    fn when_bindings_are_not_in_the_file() {
        let conf = defaults_conf();
        assert!(!conf.contains("bindd = , Escape"));
        assert!(!conf.contains("bindd = , Return"));
        assert!(!conf.contains("bindd = CTRL ALT, p"));
    }

    #[test]
    fn pause_chord_as_global_binding_uses_pause_action() {
        let text = r#"{"bindings": [{"key": "ctrl+option+p", "command": "voice.pause"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        assert!(generate(&bindings, Path::new(EXE))
            .expect("generates")
            .contains("bindd = CTRL ALT, p, voice.pause, exec, '/usr/bin/jisuno' ctl pause\n"));
    }

    #[test]
    fn keysyms_for_punctuation_and_named_keys() {
        assert_eq!(key_keysym(","), "comma");
        assert_eq!(key_keysym("["), "bracketleft");
        assert_eq!(key_keysym("escape"), "Escape");
        assert_eq!(key_keysym("return"), "Return");
        assert_eq!(key_keysym("f12"), "F12");
        assert_eq!(key_keysym("q"), "q");
    }

    #[test]
    fn hold_keysyms_cover_all_sides() {
        assert_eq!(hold_keysym(HoldSide::RightOption), "Alt_R");
        assert_eq!(hold_keysym(HoldSide::RightCmd), "Super_R");
        assert_eq!(hold_keysym(HoldSide::RightCtrl), "Control_R");
        assert_eq!(hold_keysym(HoldSide::RightShift), "Shift_R");
    }

    #[test]
    fn hold_dictate_on_non_default_key_and_chord_mods_order() {
        let text = r#"{"bindings": [
            {"key": "right_shift", "hold": true, "command": "voice.dictate"},
            {"key": "ctrl+option+shift+cmd+f5", "command": "model.warm"}
        ]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        let conf = generate(&bindings, Path::new(EXE)).expect("generates");
        assert!(conf.contains(
            "bindd = , Shift_R, voice.dictate, exec, '/usr/bin/jisuno' ctl dictate-start\n"
        ));
        assert!(conf.contains("bindr = SHIFT, Shift_R, exec, '/usr/bin/jisuno' ctl dictate-stop\n"));
        assert!(conf.contains(
            "bindd = CTRL ALT SHIFT SUPER, F5, model.warm, exec, '/usr/bin/jisuno' ctl warm\n"
        ));
    }

    #[test]
    fn non_hold_dictate_is_skipped_with_comment() {
        let text = r#"{"bindings": [{"key": "ctrl+option+d", "command": "voice.dictate"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        let conf = generate(&bindings, Path::new(EXE)).expect("generates");
        assert!(!conf.contains("bind = CTRL ALT, d"));
        assert!(conf.contains("# skipped: voice.dictate has no hands-free action on a chord"));
    }

    #[test]
    fn session_bind_for_escape_matches_spec_strings() {
        let bindings = keybindings::defaults();
        let esc = bindings
            .bindings
            .iter()
            .find(|b| {
                b.command == Command::Cancel && b.when == Some(crate::keybindings::When::Listening)
            })
            .expect("default escape binding");
        assert_eq!(
            session_bind_argv(esc, Path::new(EXE)).expect("bind"),
            Some(vec![
                "keyword".to_string(),
                "bind".to_string(),
                ",Escape,exec,'/usr/bin/jisuno' ctl cancel".to_string(),
            ])
        );
        assert_eq!(
            session_unbind_argv(esc),
            vec![
                "keyword".to_string(),
                "unbind".to_string(),
                ",Escape".to_string()
            ]
        );
    }

    #[test]
    fn session_bind_for_pause_uses_mods() {
        let bindings = keybindings::defaults();
        let pause = bindings
            .bindings
            .iter()
            .find(|b| b.command == Command::Pause)
            .expect("default pause binding");
        assert_eq!(
            session_bind_argv(pause, Path::new(EXE))
                .expect("bind")
                .expect("pause has an action")[2],
            "CTRL ALT,p,exec,'/usr/bin/jisuno' ctl pause"
        );
        assert_eq!(session_unbind_argv(pause)[2], "CTRL ALT,p");
    }

    #[test]
    fn ctl_action_edges() {
        let text = r#"{"bindings": [{"key": "ctrl+option+u", "when": "listening", "command": "model.unload"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        assert!(session_bind_argv(&bindings.bindings[0], Path::new(EXE))
            .expect("bind")
            .is_some());
        assert_eq!(
            ctl_action(Command::Dictate, Edge::Release),
            Some("dictate-stop")
        );
        assert_eq!(ctl_action(Command::HandsFreeToggle, Edge::Release), None);
        assert_eq!(ctl_action(Command::Cancel, Edge::Release), None);
    }

    #[test]
    fn other_path_points_at_the_file_the_target_did_not_write() {
        let conf = Path::new("/home/u/.config/hypr/jisuno.conf");
        let lua = Path::new("/home/u/.config/jisuno/shortcuts.lua");
        assert_eq!(BindTarget::Conf.other_path(conf, lua), lua);
        assert_eq!(BindTarget::ShortcutsLua.other_path(conf, lua), conf);
    }

    #[test]
    fn emitted_keys_match_compact_id_for_reordered_modifiers() {
        // `parse` rejects non-canonical modifier order, so build the chord
        // directly: the emitted `o.bind` string still sorts like the id.
        let binding = Binding {
            key: Key::Chord {
                modifiers: vec![Modifier::Opt, Modifier::Ctrl],
                key: "w".to_string(),
            },
            hold: false,
            when: None,
            command: Command::Warm,
        };
        assert_eq!(omarchy_keys(&binding), "CTRL + ALT + W");
        assert_eq!(
            omarchy_keys(&binding).replace(' ', ""),
            omarchy_compact_id(&binding)
        );
    }

    #[test]
    fn hold_without_release_action_emits_a_press_bind() {
        // `model.warm` has a press action but no release one, so a hold key
        // for it is a single-fire `o.bind`, not an `o.bind_hold`.
        let text =
            r#"{"bindings": [{"key": "right_option", "hold": true, "command": "model.warm"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        let lua = generate_shortcuts_lua(&bindings, Path::new(EXE)).expect("valid");
        assert!(lua.contains("o.bind(\"ALT + Alt_R\", \"model.warm\""));
        assert!(!lua.contains("o.bind_hold"));
    }

    #[test]
    fn chord_dictate_is_a_skip_comment_in_lua_output() {
        let text = r#"{"bindings": [{"key": "ctrl+option+d", "command": "voice.dictate"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        let lua = generate_shortcuts_lua(&bindings, Path::new(EXE)).expect("valid");
        assert!(lua.contains(
            "-- skipped: voice.dictate has no hands-free action on a chord; hold it instead"
        ));
    }

    #[test]
    fn conf_path_prefers_xdg_then_home() {
        assert_eq!(
            conf_path(Some(Path::new("/x/cfg")), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/x/cfg/hypr/jisuno.conf"))
        );
        assert_eq!(
            conf_path(None, Some(Path::new("/home/u"))),
            Some(PathBuf::from("/home/u/.config/hypr/jisuno.conf"))
        );
        assert_eq!(
            conf_path(Some(Path::new("")), Some(Path::new("/home/u"))),
            Some(PathBuf::from("/home/u/.config/hypr/jisuno.conf"))
        );
        assert_eq!(conf_path(None, None), None);
    }

    #[test]
    fn tilde_path_only_under_home() {
        let home = Path::new("/home/u");
        assert_eq!(
            tilde_path(Path::new("/home/u/.config/hypr/jisuno.conf"), Some(home)),
            PathBuf::from("~/.config/hypr/jisuno.conf")
        );
        assert_eq!(
            tilde_path(Path::new("/etc/hypr/jisuno.conf"), Some(home)),
            PathBuf::from("/etc/hypr/jisuno.conf")
        );
        assert_eq!(
            tilde_path(Path::new("/home/u/x"), None),
            PathBuf::from("/home/u/x")
        );
    }

    #[test]
    fn exe_path_is_always_single_quoted() {
        assert_eq!(
            exec_line(Path::new("/opt/my apps/jisuno"), "toggle").expect("valid"),
            "exec, '/opt/my apps/jisuno' ctl toggle"
        );
        assert_eq!(
            exec_command(Path::new("/usr/bin/jisuno"), "toggle").expect("valid"),
            "'/usr/bin/jisuno' ctl toggle"
        );
        assert_eq!(
            exec_command(Path::new("/opt/it's/jisuno"), "toggle").expect("valid"),
            r"'/opt/it'\''s/jisuno' ctl toggle"
        );
    }

    #[test]
    fn exe_path_with_hash_comma_or_newline_is_rejected() {
        for bad in ["/opt/a#b/jisuno", "/opt/a,b/jisuno", "/opt/a\nb/jisuno"] {
            let error = exec_command(Path::new(bad), "toggle").unwrap_err();
            assert!(
                error.to_string().contains("cannot hold"),
                "{bad:?}: {error}"
            );
        }
        let text = r#"{"bindings": [{"key": "ctrl+option+p", "command": "voice.pause"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        assert!(generate(&bindings, Path::new("/opt/a#b/jisuno")).is_err());
        assert!(session_bind_argv(&bindings.bindings[0], Path::new("/opt/a,b/jisuno")).is_err());
    }

    #[test]
    fn source_line_format() {
        assert_eq!(
            source_line(Path::new("/home/u/.config/hypr/jisuno.conf")),
            "source = /home/u/.config/hypr/jisuno.conf"
        );
    }

    #[test]
    fn omarchy_target_selection() {
        // A sourced .conf always wins, even on Omarchy.
        assert_eq!(select_target(true, true, true), BindTarget::Conf);
        assert_eq!(select_target(true, false, false), BindTarget::Conf);
        // Omarchy's lua layout (stray unsourced .conf, if any) takes shortcuts.lua.
        assert_eq!(select_target(false, true, false), BindTarget::ShortcutsLua);
        // OMARCHY_PATH counts without the lua file (e.g. an XDG-moved dir).
        assert_eq!(select_target(false, false, true), BindTarget::ShortcutsLua);
        // Stock Hyprland without the source line yet still takes the .conf.
        assert_eq!(select_target(false, false, false), BindTarget::Conf);
    }

    #[test]
    fn conf_source_detection_ignores_comments() {
        assert!(conf_sources_jisuno("source = ~/.config/hypr/jisuno.conf\n"));
        assert!(!conf_sources_jisuno(
            "# source = ~/.config/hypr/jisuno.conf\n"
        ));
        assert!(!conf_sources_jisuno(""));
        assert!(!conf_sources_jisuno("bind = SUPER, Q, exec, kitty\n"));
        // A filename boundary on both sides: backups and longer names do
        // not count, while a quoted path still does.
        assert!(conf_sources_jisuno(
            "  source=\"~/.config/hypr/jisuno.conf\"\n"
        ));
        assert!(!conf_sources_jisuno("source = ~/jisuno.conf.bak\n"));
        assert!(!conf_sources_jisuno(
            "source = ~/.config/hypr/xjisuno.conf\n"
        ));
    }

    #[test]
    fn shortcuts_lua_paths() {
        let xdg = Path::new("/x");
        let home = Path::new("/h");
        assert_eq!(
            shortcuts_lua_path(Some(xdg), Some(home)),
            Some(PathBuf::from("/x/jisuno/shortcuts.lua"))
        );
        assert_eq!(
            shortcuts_lua_path(None, Some(home)),
            Some(PathBuf::from("/h/.config/jisuno/shortcuts.lua"))
        );
        assert_eq!(
            shortcuts_lua_path(Some(Path::new("")), Some(home)),
            Some(PathBuf::from("/h/.config/jisuno/shortcuts.lua"))
        );
        assert_eq!(
            shortcuts_lua_path(None, Some(Path::new(""))),
            None,
            "empty HOME counts as unset"
        );
        assert_eq!(shortcuts_lua_path(None, None), None);
    }

    fn lua_bindings() -> Keybindings {
        // A hold (dictate), a chord (warm) and a runtime-only pause.
        let text = r#"{"bindings": [
            {"key": "right_option", "hold": true, "command": "voice.dictate"},
            {"key": "ctrl+option+w", "command": "model.warm"},
            {"key": "ctrl+option+p", "command": "voice.pause", "when": "listening"}
        ]}"#;
        keybindings::parse(text).expect("valid")
    }

    #[test]
    fn shortcuts_lua_holds_chords_and_session_comments() {
        let exe = Path::new("/home/u/.local/bin/jisuno");
        let text = generate_shortcuts_lua(&lua_bindings(), exe).expect("valid");
        // No single-fire guard: reload re-executes the file (dofile) and
        // just re-registers the same binds, so a guard would make
        // setup+reload a silent no-op.
        assert!(!text.contains("package.loaded"));
        assert!(text.contains("default dictation backend"));
        // A hold takes over Omarchy's dictation key, then binds press/release.
        assert!(text.contains("o.dictation_keys"));
        assert!(text.contains(
            "o.bind_hold(\"ALT + Alt_R\", \"voice.dictate\", \"'/home/u/.local/bin/jisuno' ctl dictate-start\", \"voice.dictate (release)\", \"'/home/u/.local/bin/jisuno' ctl dictate-stop\", { ignore_mods = true })"
        ));
        assert!(text.contains("ALT+ALT_R"));
        // A chord is one press bind.
        assert!(text.contains(
            "o.bind(\"CTRL + ALT + W\", \"model.warm\", \"'/home/u/.local/bin/jisuno' ctl warm\")"
        ));
        // Runtime-only binds stay comments.
        assert!(text.contains("voice.pause (Ctrl+Alt+P, when listening) is added at runtime"));
        // Right Alt is handed over from Omarchy's previous dictation path.
        assert!(text.contains("pcall(hl.unbind, \"ALT + Alt_R\")"));
    }

    #[test]
    fn shortcuts_lua_without_dictate_hold_keeps_omarchy_keys() {
        let text = r#"{"bindings": [{"key": "ctrl+option+w", "command": "model.warm"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        let text = generate_shortcuts_lua(&bindings, Path::new("/home/u/.local/bin/jisuno"))
            .expect("valid");
        assert!(!text.contains("hl.unbind"));
    }

    #[test]
    fn shortcuts_lua_rejects_bad_exe_paths() {
        let bindings = lua_bindings();
        for bad in ["/opt/a\"b/jisuno", "/opt/a\\b/jisuno", "/opt/a\nb/jisuno"] {
            let error = generate_shortcuts_lua(&bindings, Path::new(bad)).unwrap_err();
            assert!(
                error.to_string().contains("generated Lua"),
                "{bad:?}: {error}"
            );
        }
    }
}
