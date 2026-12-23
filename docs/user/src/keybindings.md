# Keybindings

The keys below are the defaults. They are stored in `~/.config/jisuno/keybindings.json`. The file format and key
spelling are in [Config files](config-files.md).

## Default keys

| Command | Key | File form | What it does |
|---|---|---|---|
| `voice.dictate` | Right ⌥ (Right Alt) | `right_option`, `"hold": true` | Hold, speak, let go. The text goes in at the cursor. |
| `voice.cancel` | Esc | `escape`, `"when": "listening"` | Cancels while Jisuno listens. Nothing is inserted. |
| `model.warm` | ⌃⌥W | `ctrl+option+w` | Loads the model ahead of time. |
| `jisuno.settings` | ⌃⌥, | `ctrl+option+,` | Opens Settings. |

Two commands have no default key: `model.unload` and `jisuno.menu` (opens the panel).

Esc is taken from the other apps only while Jisuno listens.

## Rules for the hold key

- It works alone. If you press another key during the hold, the hold is dropped and the combination goes to the app.
- A press shorter than 150 ms is a tap, and nothing happens.
- It must be a modifier on the right side: `right_option`, `right_cmd`, `right_shift` or `right_ctrl`.

## Change a key

- **macOS:** in **Settings → Keys**, click a key and press the new one. Esc cancels. If another command has that
  key, the row names it, and **Use it here** moves the key. **Reset** brings the default back.
- **Linux:** Hyprland owns the keys. Change them in `keybindings.json` and save. Jisuno writes them to Hyprland
  again and reloads it. See [Linux](linux.md).
- **By hand:** edit `key` in the file, or delete an entry to leave its command without a key.

A file with a mistake is not used. The keys from before stay, and the overlay and **Settings → Advanced** show the
line.

## Reserved keys

| Key | Why |
|---|---|
| Fn or Globe | Apple dictation uses it |
| A left modifier as the hold key | Everyday shortcuts use it |
| ⌘Space, ⌃Space, ⌘Tab, ⌘Q, ⌘H | macOS uses them |
| Esc or Return without `when` | Other apps need them |
| A plain letter without a modifier | It would stop you typing |

⌘W, ⌘S, ⌘Z, ⌘C, ⌘V, ⌘X, ⌘A, ⌘M and ⌘, are allowed, with a warning: other apps no longer get them.

## Files from older versions

Bindings for `voice.command`, `voice.confirm`, `voice.hands_free_toggle` and `voice.pause` are skipped. The rest of
the file works as before, and you can delete those lines.
