//! Hyprland (Wayland) bindings generated from `keybindings.json`.
//!
//! Wayland has no global key tap, so on Linux the compositor owns the keys.
//! `jisuno setup hyprland` writes [`generate`]'s output to
//! `~/.config/hypr/jisuno.conf`; the user adds `source = …` to `hyprland.conf`
//! (Jisuno never edits that file). Each bind runs `jisuno ctl <action>`, a
//! client that sends one line to the app's control socket.
//!
//! Bindings with a `when` (for example Esc while listening) are not written
//! to the file. The app adds them at session start with [`session_bind_argv`]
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

/// The `bind`/`bindr` lines for one global binding, or `None` when the
/// command cannot run from a press or release edge.
fn global_lines(binding: &Binding, exe: &Path) -> Result<Option<String>> {
    let (mods, key) = mods_and_key(&binding.key);
    if binding.hold {
        let Key::Hold(side) = binding.key else {
            return Ok(None);
        };
        let Some(press) = ctl_action(binding.command, Edge::Press) else {
            return Ok(None);
        };
        let mut out = format!("bind = {mods}, {key}, {}\n", exec_line(exe, press)?);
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
            "bind = {mods}, {key}, {}\n",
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
bind = , Alt_R, exec, '/usr/bin/jisuno' ctl dictate-start
bindr = ALT, Alt_R, exec, '/usr/bin/jisuno' ctl dictate-stop

# voice.command (Right Super)
bind = , Super_R, exec, '/usr/bin/jisuno' ctl command-start
bindr = SUPER, Super_R, exec, '/usr/bin/jisuno' ctl command-stop

# model.warm (Ctrl+Alt+W)
bind = CTRL ALT, w, exec, '/usr/bin/jisuno' ctl warm

# voice.hands_free_toggle (Ctrl+Alt+Space)
bind = CTRL ALT, space, exec, '/usr/bin/jisuno' ctl toggle

# jisuno.settings (Ctrl+Alt+,)
bind = CTRL ALT, comma, exec, '/usr/bin/jisuno' ctl settings

# Bound by jisuno only while its context is active (not in this file):
# voice.cancel (Esc, when listening) -> jisuno ctl cancel
# voice.cancel (Esc, when confirming) -> jisuno ctl cancel
# voice.confirm (Return, when confirming) -> jisuno ctl confirm
# voice.pause (Ctrl+Alt+P, when listening) -> jisuno ctl pause
";
        assert_eq!(defaults_conf(), expected);
    }

    #[test]
    fn hold_emits_bind_and_bindr_and_chord_emits_bind_only() {
        let conf = defaults_conf();
        assert!(conf.contains("bind = , Alt_R, exec, '/usr/bin/jisuno' ctl dictate-start\n"));
        assert!(conf.contains("bindr = ALT, Alt_R, exec, '/usr/bin/jisuno' ctl dictate-stop\n"));
        assert!(conf.contains("bindr = SUPER, Super_R, exec, '/usr/bin/jisuno' ctl command-stop\n"));
        assert!(conf.contains("bind = CTRL ALT, w, exec, '/usr/bin/jisuno' ctl warm\n"));
        assert!(!conf.contains("bindr = CTRL ALT"));
    }

    #[test]
    fn when_bindings_are_not_in_the_file() {
        let conf = defaults_conf();
        assert!(!conf.contains("bind = , Escape"));
        assert!(!conf.contains("bind = , Return"));
        assert!(!conf.contains("bind = CTRL ALT, p"));
    }

    #[test]
    fn pause_chord_as_global_binding_uses_pause_action() {
        let text = r#"{"bindings": [{"key": "ctrl+option+p", "command": "voice.pause"}]}"#;
        let bindings = keybindings::parse(text).expect("valid");
        assert!(generate(&bindings, Path::new(EXE))
            .expect("generates")
            .contains("bind = CTRL ALT, p, exec, '/usr/bin/jisuno' ctl pause\n"));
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
        assert!(conf.contains("bind = , Shift_R, exec, '/usr/bin/jisuno' ctl dictate-start\n"));
        assert!(conf.contains("bindr = SHIFT, Shift_R, exec, '/usr/bin/jisuno' ctl dictate-stop\n"));
        assert!(
            conf.contains("bind = CTRL ALT SHIFT SUPER, F5, exec, '/usr/bin/jisuno' ctl warm\n")
        );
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
}
