# Keybindings: rules

## 1. Source of truth

`defaults()` in `crates/jisuno-logic/src/keybindings.rs` wins over this page. The file is
`~/.config/jisuno/keybindings.json`:

```json
{"$schema": "./schemas/keybindings.schema.json", "bindings": [{"key": "right_option", "hold": true, "command": "voice.dictate"}]}
```

`command` is the name of an action. `hold` and `when` are optional. No `when` means everywhere. The key spelling,
the default keys and the reserved keys are in the user guide:
[config files](../user/src/config-files.md) and [keybindings](../user/src/keybindings.md).

## 2. Principles

1. **One key.** Hold it to dictate. No wake word, no second mode.
2. **A right-side modifier,** because those are free on a default macOS and Omarchy.
3. **Never steal a combination.** A hold counts only when no other key is pressed during it.
4. **Every key can change.** Conflicts are solved by the user, not by hidden priority rules.

## 3. Actions

`voice.dictate`, `voice.cancel`, `model.warm`, `model.unload`, `jisuno.settings`, `jisuno.menu`. The last,
and `model.unload`, have no default key.

## 4. The hold

- **Key down** opens the microphone at once, so no speech is lost. A model that is not in memory starts to load.
- **Another key during the hold** drops the hold. The audio is thrown away and the combination goes to the app.
- **Under 150 ms** is a tap: nothing shows, sounds or is written, and a load that it started stops.
- **Key up** ends the recording and writes the text.
- **The limit** is `dictation_limit_s` (default 120). The last 15 s count down. At the limit Jisuno writes the
  text, as if the key had been let go.

## 5. Esc

Esc cancels while Jisuno listens (`"when": "listening"`), and only then. At all other times it goes to the app.
On Linux the bind for Esc exists only while Jisuno listens.

## 6. Linux

Hyprland owns the keys: its binds run `jisuno ctl`. On Omarchy, Omarchy's own dictation key calls Jisuno through
the adapter that **Connect** writes, and `shortcuts.lua` holds the other keys. On plain Hyprland the binds are in
`jisuno.conf`. Jisuno writes both files again when `keybindings.json` changes.

## 7. Mistakes and warnings

- One mistake rejects the whole file, with its line. The keys from before stay.
- Mistakes: the same key twice for the same `when`, an unknown action or key, a reserved key, a hold on anything
  but one right-side modifier.
- A key that many apps use (⌘C and others) is allowed with a warning.
- Entries for actions that were removed (`voice.command`, `voice.confirm`, `voice.hands_free_toggle`,
  `voice.pause`) are skipped.

## 8. Secure Input (macOS)

While an app has a password field open, macOS sends Jisuno no keys. The icon gets the orange dot, and the panel
and the overlay name the app. The key works again when the field closes.

## 9. Recording a key in Settings (macOS)

- Click the key and press the new one. Esc cancels.
- The key tap does the recording, so it needs Accessibility. Without it, the row offers that fix.
- A key that another action has shows its name and **Use it here**, which moves the key.
- The file is written at once.
