# Settings

Open Settings from the menu bar, or press **⌃⌥,**. On Linux, run `jisuno ctl settings` (Hyprland binds call it).
Settings has eight panes. Each control writes its file at once, and the app reloads it. The files are the
source of truth. Settings is a view over them: any change you make in a file shows in Settings, and the
reverse.

The window can be resized; it starts at its usual size and goes down to 640 x 420 points. To zoom, press
**⌘ =** / **⌘ +** to zoom in, **⌘ -** to zoom out and **⌘ 0** to reset (Ctrl on Linux), or use the Zoom
control at the bottom of the sidebar. Zoom goes from 70% to 200% and lasts until the app quits.

The window has a sidebar on the left with the app name and the version and model line, then the eight panes.
Each pane is a page header and a set of cards. A card groups related rows. A row has its name and a short
description on the left, and its control on the right. Settings keys (for example `hud_confidence`) are shown
in the file and in [Config files](config-files.md), not in the rows.

| Pane | Edits | What it is for |
|---|---|---|
| General | `settings.json` | HUD overlay, insertion, session limits and sounds, login item |
| Audio | `settings.json` (`input_device`) | Choose the mic. Test the level meter. |
| Model | `settings.json` (`model`, `model_load`, `unload_after_idle_min`) | Choose, download and load the model. Streaming latency (display only; see below). |
| Keybindings | `keybindings.json` | Rebind keys. See [Keybindings](keybindings.md). |
| Commands | `voice-control-config.json` (read only here) | List built-in commands, agent-added commands and workspaces |
| Appearance | `theme.json` | Palette, appearance, accents, HUD style and latency |
| Performance | none (reads the benchmark cache) | Target numbers and the benchmark run |
| Files | all four | Open a file in your editor, or copy its last error |

## General

**Overlay** card:

| Control | Key | Default | Notes |
|---|---|---|---|
| Position | `hud` | Text cursor | Text cursor, Notch, Mouse or Off. Text cursor puts the HUD beside the line you are typing (Notch when the app does not report its cursor). Off hides the HUD. Failures still show in the popover and the icon. |
| Live text | `partials` | on | Shows finished segments in the HUD while you speak. Needs a warm model. |
| Show confidence | `hud_confidence` | on | Shows the confidence badge in the HUD and marks low-confidence words in live text. |

**Insertion** card:

| Control | Key | Default | Notes |
|---|---|---|---|
| Insert text by | `insert` | Paste | Paste keeps the clipboard. Type is used for apps in `insert_type_apps` and when paste fails. |
| Apps that take typing | `insert_type_apps` | none | Bundle IDs (macOS), shown as a list. |
| Dictionary | `dictionary` | none | The number of words, and **Edit**, which opens `settings.json` at the dictionary. See [Dictation](dictation.md#personal-dictionary). |
| Restore clipboard | `restore_clipboard` | on | Puts the previous clipboard back after a paste. |

**Session** card:

| Control | Key | Default | Notes |
|---|---|---|---|
| Dictation limit | `dictation_limit_s` | 120 | Seconds. Stepper. The HUD counts down the last 15 s. |
| Hands-free silence | `hands_free_silence_ms` | 500 | Milliseconds of silence that end a hands-free session. Hold keys ignore this. |
| Sounds | `sounds` | on | Short tones on start, stop and cancel. |
| Dictation cleanup | `dictation_cleanup` | off | Spoken punctuation ("comma", "full stop", "new line") and removal of "um" and "uh". See [Dictation](dictation.md). |
| Launch at login | `login_item` | off | macOS: works only from the installed `Jisuno.app`. Linux: writes an autostart entry. See [Install](install.md) and [Linux](linux.md). |

## Audio

- **Input device.** The system input, or one named device. A device that is not connected falls back to the
  system input with a HUD note. See [Dictation](dictation.md#microphone).
- **Test the microphone.** Shows the level meter for two seconds. Nothing is recorded.
- Warnings appear here for a Bluetooth input (lower quality, more delay).

## Model

The model list is one card per model. A selected card has a violet border. Each card shows the name, badges
(`Default`, `Streaming`, `English` or `25 languages`, the size and the licence), a one-line description, a status
(`Loaded`, `Downloaded` or `Not downloaded`) and one action (`Download`, `Use` or `Remove`).

- **Model.** Parakeet TDT 0.6B v3 int8 (default, about 650 MB), v2 int8 (English, optional) or Nemotron
  Speech Streaming 0.6B int8 (English, streaming). One model is loaded at a time. Switching unloads the
  current one.
- **Streaming latency.** This card shows only for a streaming model (Nemotron). It lists 80, 160, 560 and
  1120 ms. Lower latency shows words sooner. Higher is more accurate. The app does not apply the choice yet:
  it uses the model default, 560 ms. `jisuno transcribe --latency-ms` sets it on the command line. See
  [Models](models.md#nemotron-cache-aware-streaming).
- **Memory.** `Load`: `On demand` (default) or `At login`. `Unload after idle (min)`: default 10, `0` means
  never. **Warm now** and **Unload now** load or unload the model, the same as `⌃⌥W` and `jisuno model`. A
  status line shows the current state.
- Download fetches the selected model with progress. It can be resumed. See [Models](models.md).

## Keybindings

Each row is one command with its key and its context. The rows cover every bindable command. Click a key and
press the new chord, or hold the right-side modifier for a hold key. Esc cancels the change.

- If the key is already used, the row names the other command. **Replace** moves the key, and the other
  command loses it. **Cancel** keeps the old key.
- **Set to default** restores one command's key. There is no global reset.
- A common app shortcut shows a warning badge. The binding is accepted.
- An invalid binding is refused with the message from [Keybindings](keybindings.md#reserved-keys).

On Linux the pane is read only. Keys come from Hyprland. **Write Hyprland config** writes
`~/.config/hypr/jisuno.conf` from `keybindings.json` (or `~/.config/jisuno/shortcuts.lua` on Omarchy), the same
as `jisuno setup hyprland`. Add the `source` line to your Hyprland config yourself (stock Hyprland only;
Omarchy loads the file itself). See [Linux](linux.md).

## Commands

Read only. The pane shows:

- **Built in**: the commands from the file, without `"agent": true`.
- **Added by agents (N)**: commands added with `jisuno control add`. They carry `"agent": true`.
- **Workspaces**: the workspace layouts from the file.

To change a command, edit `voice-control-config.json` or use `jisuno control` ([Agents](agents.md)).
[Voice commands](commands.md) describes the format.

## Appearance

| Control | Key | Values |
|---|---|---|
| Palette | `name` | `jisuno-dark` (default) or `jisuno-light`. Used when Appearance is `fixed`. |
| Appearance | `appearance` | `system` (follows macOS) or `fixed` |
| Dictate accent | `accent_dictate` | `#rrggbb` |
| Command accent | `accent_command` | `#rrggbb` |
| HUD style | `hud.style` | `island` (the only value) |
| Show latency in HUD | `hud.show_latency` | off by default. Adds the key-up to text time in milliseconds to the `Inserted` line. |

## Performance

The pane shows the targets from the design and the last measured values, with PASS or FAIL for each row.

- **Run benchmark** runs `jisuno-bench` from inside `Jisuno.app`, with the selected model. It uses synthetic
  audio, because the app passes no fixtures. The decode and key-up times are real. Word error rate is `n/a`.
- The result is cached in `~/Library/Caches/jisuno/bench/`. The newest result is shown after a restart.
- If `jisuno-bench` is missing from the bundle, the pane says how to run it from a checkout.

Method and numbers: [Models](models.md#memory-and-speed) and
[`crates/jisuno-asr/PERF.md`](../../../crates/jisuno-asr/PERF.md).

## Files

- **Open file.** Opens one of the four files in your default editor.
- **Copy error.** Copies the last error for that file.
- The folder is `~/.config/jisuno/`. Each file has a `$schema` key, so an editor can check it. See
  [Config files](config-files.md).
