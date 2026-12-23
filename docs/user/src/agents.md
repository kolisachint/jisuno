# Control from scripts and agents

`jisuno ctl` sends one request to the running app over its socket. Hyprland's key binds and the Omarchy bar item use
the same command.

| Command | Effect |
|---|---|
| `jisuno ctl dictate-start` / `dictate-stop` | press and release of the dictation key |
| `jisuno ctl cancel` | Esc |
| `jisuno ctl settings` | open Settings |
| `jisuno ctl menu` | open or close the panel |
| `jisuno ctl setup` | open Setup |
| `jisuno ctl warm` / `unload` | load the model, or free its memory |
| `jisuno ctl status` | print `warm`, `loading` or `unloaded` |
| `jisuno ctl status --waybar` | print one line of JSON for Waybar (Linux) |
| `jisuno ctl recent` | print the last five dictations as JSON, newest first |
| `jisuno ctl copy <n>` | copy one of them; `0` is the newest |
| `jisuno ctl fix <name>` | do what the button of a missing step does, for example `connect-key` |
| `jisuno ctl quit` | quit the app |

The socket is `~/Library/Application Support/jisuno/jisuno.sock` on macOS and `$XDG_RUNTIME_DIR/jisuno/jisuno.sock`
on Linux (`~/.local/state/jisuno/jisuno.sock` when that variable is not set). Only your user can open it.

Without the app, the command prints `error: Jisuno is not running` and exits `1`. `status --waybar` still exits `0`,
so Waybar keeps its module.

## Model commands

`jisuno model status`, `jisuno model warm` and `jisuno model unload` do the same as the `ctl` commands. They exit `1`
with an error when they fail:

| Message | Cause |
|---|---|
| `error: Jisuno is not running` | The app is not running. |
| `error: model not installed` | `warm` ran before the model was downloaded. |
| `error: busy` | `unload` ran during a dictation. Try again when it is over. |

## Settings from a script

The settings are plain JSON in `~/.config/jisuno/`. Write a file and the app uses it at once. A file with a mistake
is not used. See [Config files](config-files.md).
