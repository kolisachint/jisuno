# Settings

Open Settings from the menu bar icon, the panel, or with **⌃⌥,** (Ctrl+Alt+, on Linux).

Every control writes its file at once, and Jisuno uses it at once. The files are the source of truth: a change you
make in a file shows in Settings, and the other way round. The keys behind the controls are in
[Config files](config-files.md).

Type in the search field to find a setting. Zoom with **⌘ +**, **⌘ -** and **⌘ 0** (Ctrl on Linux), or with the control
at the bottom of the sidebar.

## General

| Control | Key | Default | Notes |
|---|---|---|---|
| Position | `hud` | Text cursor | Where the overlay shows: Text cursor, Top, Mouse or Off. |
| Live text | `partials` | on | Words appear as you speak. |
| Show how sure Jisuno is | `hud_confidence` | on | The score, and yellow and red words. |
| Insert by | `insert` | Paste (macOS), Type (Linux) | Paste keeps your clipboard. Type is the fallback. |
| Apps that take typing | `insert_type_apps` | none | Apps that only accept typed text. |
| Dictionary | `dictionary` | none | Words the model gets wrong. See [Dictation](dictation.md#personal-dictionary). |
| Restore clipboard | `restore_clipboard` | on | Puts back what you copied after a paste. |
| Dictation limit | `dictation_limit_s` | 2 min | The last 15 seconds count down. |
| Sounds | `sounds` | on | A short tone on start, stop and cancel. |
| Start at login | `login_item` | off | macOS: only from the installed `Jisuno.app`. Linux: writes an autostart entry. |

## Audio

- **Microphone.** The system input, or one device. A device that is not connected falls back to the system input, and
  the overlay says so.
- **Test the microphone.** Shows the level for two seconds. Nothing is recorded.

## Model

One card for each speech model, with its languages, licence and size. A card has one button: **Download**, **Use** or
**Remove**. One model is in memory at a time.

- **Streaming delay** (Nemotron): 80, 160, 560 or 1120 ms. Shorter shows words sooner. Longer makes fewer mistakes.
- **Load:** on first use, or at login.
- **Unload after idle:** in minutes; `0` keeps the model in memory.

See [Models](models.md).

## Keys

One row for each command. On macOS, click a key and press the new one. On Linux, Hyprland owns the keys, so the pane
shows them and opens `keybindings.json`. See [Keybindings](keybindings.md).

## Appearance

| Control | Key | Notes |
|---|---|---|
| Follow the system | `appearance` | Light by day, dark by night, as your system does. |
| Palette | `name` | Dark or light, when Jisuno does not follow the system. |
| Accent | `accent_dictate` | Used while you dictate. Change it in `theme.json`. |
| Show time taken | `hud.show_latency` | Milliseconds on the Inserted message. |

The overlay is always dark, so it reads on any app.

## Permissions, Omarchy or Hyprland

What the system lets Jisuno do, with one button for anything that is missing. **Open setup** shows the first-run steps
again. On Omarchy, **Undo** gives the dictation key back to the tool that had it. See [Permissions](permissions.md)
and [Linux](linux.md).

## Advanced

- **Settings files.** Opens each file in your editor, and shows the line of a mistake.
- **Speed targets.** What Jisuno aims for, next to what it measured on this computer. **Measure** runs
  `jisuno-bench` with the selected model and made-up audio. It is part of `Jisuno.app`; other builds need it next to
  the `jisuno` program.
