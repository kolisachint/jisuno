# Config files

Jisuno keeps its settings in three files in `~/.config/jisuno/`:

| File | What it holds |
|---|---|
| `settings.json` | Model, microphone, limits, insertion, overlay, sounds, start at login. See the table below. |
| `keybindings.json` | Key bindings. See [Keybindings](keybindings.md). |
| `theme.json` | Theme, accent colour and overlay details. See the `theme.json` section below. |

The Settings window edits these files. You can also edit them by hand in any editor.

## First run

On first run Jisuno writes all three files in full, with every key set to its default. It also writes
the JSON Schemas to `~/.config/jisuno/schemas/`. Each file starts with a `$schema` key that points to
its schema in that folder, so editors can complete and check the file. No network is needed.

## Hot reload and errors

- Save a file and the change is live. You do not restart Jisuno.
- A file with a mistake is not used. What was live before stays live, or the defaults at launch.
- The overlay shows the first mistake once. **Settings → Advanced** shows it on the row of the file.

A message names the file, the line and the problem:

```
keybindings.json:12: unknown key "hald"
```

Keys you leave out use their defaults. A key that Jisuno does not know is a mistake. There is one exception: keys of
older versions that Jisuno no longer has are skipped, so an old file still works. These are `hands_free_silence_ms` in
`settings.json`, the voice command and hands-free bindings in `keybindings.json`, and `accent_command` and `hud.style` in
`theme.json`. `voice-control-config.json` is no longer read. You can delete it.

## settings.json

| Key | Type | Default | Values and meaning |
|---|---|---|---|
| `$schema` | string | none | Path to the local schema. Keep it. |
| `model` | string | `nemotron-speech-streaming-en-0.6b-int8` | `nemotron-speech-streaming-en-0.6b-int8` (English, streaming), `parakeet-tdt-0.6b-v3-int8` (multilingual, also the fallback) or `parakeet-tdt-0.6b-v2-int8` (English only). See [Models](models.md). |
| `model_latency_ms` | integer or null | `null` | Streaming latency for `nemotron-speech-streaming-en-0.6b-int8`: `80`, `160`, `560` or `1120` ms. Lower shows words sooner; higher is more accurate. `null` uses the model default (560). Ignored by Parakeet. Changing it restarts the model in the running app. |
| `model_load` | enum | `on_demand` | `on_demand` loads when you start speaking. `at_login` loads at login. |
| `unload_after_idle_min` | integer, 0 or more | `10` | Minutes without use before the model unloads. `0` means never. |
| `input_device` | string | `system` | `system` for the system input, or the exact name of a device. If the device is not connected, Jisuno uses the system input and says so. |
| `dictation_limit_s` | integer, 10 to 600 | `120` | Longest dictation in seconds. Then the text goes in as if you had let go. |
| `partials` | boolean | `true` | Show the words while you speak. |
| `hud_confidence` | boolean | `true` | Show the score on the overlay, and unsure words in yellow and red. |
| `insert` | enum | `paste` on macOS, `type` on Linux | `paste` (with clipboard save and restore) or `type` (key events). |
| `insert_type_apps` | array of bundle IDs | `[]` | Apps that always get typed text instead of paste. |
| `restore_clipboard` | boolean | `true` | Restore the clipboard after a paste. |
| `sounds` | boolean | `true` | Short tones on start, stop and cancel. |
| `hud` | enum | `caret` | Where the overlay shows: `caret` (beside the text cursor, falling back to `notch` when the app does not report one), `notch`, `cursor` (the mouse pointer) or `off`. On Linux `caret` is the top of the focused monitor. |
| `dictation_cleanup` | boolean | `false` | Turns spoken punctuation ("comma", "full stop", "question mark", "colon", "semicolon", "new line", "new paragraph") into punctuation and line breaks, and removes the filler words "um", "uh", "uhm" and "erm", in dictated text. Off keeps the model's text as it is. The bare word "period" is not converted. See [Dictation](dictation.md). |
| `dictionary` | object | `{}` | Personal dictionary: keys are what the model writes for a word it gets wrong (whole words, any case), values are how to write it, for example `{"jisu no": "Jisuno"}`. Applied to dictated text before it is inserted. An empty key or value is an error. See [Dictation](dictation.md#personal-dictionary). |
| `login_item` | boolean | `false` | Start at login. macOS: only from the installed `Jisuno.app`. Linux: writes an autostart entry. |

## keybindings.json

```json
{
  "$schema": "./schemas/keybindings.schema.json",
  "bindings": [
    {"key": "right_option", "hold": true, "command": "voice.dictate"},
    {"key": "escape", "when": "listening", "command": "voice.cancel"}
  ]
}
```

Each entry in `bindings` has:

- `key` (required): the key, spelled as below.
- `command` (required): a command ID. The IDs are listed in [Keybindings](keybindings.md).
- `hold` (optional, default `false`): `true` makes the key a hold key. Only the right-side modifiers
  can be hold keys.
- `when` (optional): `listening`. Leave it out for a global binding.

Key spelling:

- Lowercase. Join parts with `+`.
- Modifiers come first, in this order: `ctrl+option+shift+cmd`. Example: `ctrl+option+w`.
- Modifier names: `ctrl`, `option`, `shift`, `cmd`.
- Hold keys: `right_option`, `right_cmd`, `right_shift`, `right_ctrl`. There are no `left_*` names.
- Key names: letters `a` to `z`, digits `0` to `9`, the punctuation keys `,` `.` `/` `;` `'` `[` `]` `-`
  `=`, and `space`, `escape`, `return`, `tab`, `delete`, `f1` to `f20`.

Uppercase is rejected. Write `ctrl+option+w`, not `Ctrl+Option+W`.

## theme.json

```json
{
  "$schema": "./schemas/theme.schema.json",
  "name": "jisuno-dark",
  "appearance": "system",
  "accent_dictate": "#8b5cf6",
  "hud": {"show_latency": false}
}
```

| Key | Type | Default | Values and meaning |
|---|---|---|---|
| `$schema` | string | none | Path to the local schema. Keep it. |
| `name` | enum | `jisuno-dark` | `jisuno-dark` or `jisuno-light`. The palette, used when `appearance` is `fixed`. |
| `appearance` | enum | `system` | `system` follows the light and dark mode of your system. `fixed` always uses `name`. |
| `accent_dictate` | string, `#rrggbb` | `#8b5cf6` | Dictation accent (violet), lowercase hex, for example `#8b5cf6`. |
| `hud.show_latency` | boolean | `false` | Show the time in milliseconds after the Inserted line. |

Every key is optional. A key you leave out uses its default. An invalid value is rejected like any other
invalid file: the last good theme stays live. Where the overlay shows is set in `settings.json` (`hud`), and
live partial text is set in `settings.json` (`partials`).

## Environment variables

Flags override their variables. `transcribe` and `serve` also read the model and timing variables.

| Variable | Used by | Meaning |
|---|---|---|
| `JISUNO_CONFIG_DIR` | app | Config folder. Default `~/.config/jisuno`. |
| `JISUNO_MODELS_DIR` | all | Model folder. Default `~/Library/Application Support/jisuno/models` on macOS, `~/.local/share/jisuno/models` on Linux. |
| `JISUNO_MODEL` | `transcribe`, `serve` | Model id. Default `parakeet-tdt-0.6b-v3-int8`. |
| `JISUNO_SILENCE_MS` | `transcribe`, `serve` | Trailing silence before the capture ends, in ms. Default `600`. |
| `JISUNO_PARTIAL_MS` | `serve` | Minimum gap between `PARTIAL` lines, in ms. Default `400`. `0` turns partials off. |
| `JISUNO_LOG_TEXT` | app | `1` puts dictated and partial text in the logs. Default: counts only. |
| `SSL_CERT_FILE` | downloads | PEM bundle of extra trusted CA certificates. |
| `JISUNO_BIN` | hoocode TUI | Path to the `jisuno` binary that the TUI starts. See [Use from a TUI](tui.md). |

Developer variables (`JISUNO_PROFILE`, `JISUNO_FAKE_WORKER`, the `JISUNO_DEBUG_*` hooks in `dev` builds, and the
test fixture variables) are in the [developer guide](../../dev/src/building.md).
