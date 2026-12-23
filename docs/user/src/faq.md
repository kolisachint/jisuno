# FAQ

## Privacy and network

**Does Jisuno send my voice anywhere?**
No. Recognition runs on your computer. Audio stays in memory while you hold the key and is dropped after it is
transcribed. Jisuno never writes audio to disk.

**Is there telemetry or an update check?**
No. The only network use is downloading a model. Updates are manual.

**What does Jisuno keep, and where?**

| Data | Where | Lifetime |
|---|---|---|
| Settings, keys and theme | `~/.config/jisuno/` | until you delete them |
| Models | `~/Library/Application Support/jisuno/models/`, on Linux `~/.local/share/jisuno/models/` | until you remove them |
| Recent (the last five dictations) | memory | until you quit |
| Benchmark results | `~/Library/Caches/jisuno/bench/`, on Linux `~/.cache/jisuno/bench/` | until you delete them |
| Log | `~/Library/Logs/Jisuno/`, on Linux `~/.local/state/jisuno/` | two files of at most 5 MB |

Logs hold counts, not speech. `JISUNO_LOG_TEXT=1` adds the text, for debugging only.

## Offline

**Does it work offline?**
Yes, once the model is downloaded.

**Do I need an account?**
No.

## Models

**Which model should I use?**
Nemotron, the default, for English: words appear while you speak. Parakeet v3 for 25 languages: words appear in groups
after short pauses. Parakeet v2 is an English version of it. See [Models](models.md).

**Why is the first dictation slow?**
The model loads on demand. Press `⌃⌥W` after login, or set `model_load` to `at_login`. See [Models](models.md).

## Memory

**How much memory does it use?**
With the model loaded, about 1.1 GB, in a helper process (`jisuno asr-worker`). With the model unloaded, the app
uses 32 to 39 MB.

**Why is it unloaded most of the time?**
The model unloads after 10 minutes without use
(`unload_after_idle_min`). Set it to `0` to keep the model loaded. `jisuno model unload` unloads it now.

## Keys

**Why Right Option?**
It is free on most keyboards when it is held alone. The left modifiers are part of everyday shortcuts, and Fn belongs
to Apple dictation.

**Can I change the keys?**
Yes. The hold key must be a right-side modifier. See
[Keybindings](keybindings.md).

**Why does nothing happen when I hold the key?**
Look at the icon in the bar. An orange dot means that Jisuno needs you: open the panel and press the button. A red dot
means that an app has a password field open.

## Password fields

**What does "Key paused" mean?**
On macOS, an app with an open password field keeps all keys to itself. Terminal does this when **Secure Keyboard
Entry** is on. Jisuno works again when the field closes.

## Permissions

**Why two permissions?**
Microphone to hear you. Accessibility to see the hold key and to type your words. See [Permissions](permissions.md).

**Why does macOS ask again after an update?**
macOS ties the permissions to the app's signature, and an unsigned release has a new one each time. The panel asks once,
with one button for each permission.

## Dictation

**Does it have voice commands or a hands-free mode?**
No. Jisuno is a dictation tool with one key. Hold it, speak, let go.

**Can I say "comma" or "new line"?**
Not by default. With `dictation_cleanup` on (off by default), "comma", "full stop", "question mark" and "new line" become punctuation and line breaks. Otherwise the model's own punctuation and casing are used. See [Dictation](dictation.md).

**Can I edit text by voice ("delete that")?**
No.

**Why did my text go to Recent instead of the app?**
The app was gone when the text was ready, or Jisuno could not type (Accessibility is off, or `wtype` is missing). Click
the text in Recent to copy it.

**What if an app ignores paste?**
Add it to `insert_type_apps` in `settings.json`, or set **Settings → General → Insert by** to Type. The text is then typed as key events.

**How long can I dictate?**
Two minutes (`dictation_limit_s`, up to 10 minutes). The overlay counts down the last 15 seconds.

## Install and removal

**Why does macOS block the app?**
An unsigned build is blocked by Gatekeeper. Open **System Settings → Privacy & Security** and choose **Open
Anyway**. See [Install](install.md).

**How do I update?**
Download the new zip from Releases. Jisuno does not check for updates.

**How do I uninstall it completely?**
Turn off **Start at login** in Settings → General first. Then delete `Jisuno.app` and these folders:

```text
~/Library/Application Support/jisuno     models (about 650 MB or more)
~/.config/jisuno                         settings
~/Library/Caches/jisuno                  benchmark results
~/Library/Logs/Jisuno                    app log (jisuno.log, jisuno.log.1)
~/Library/Preferences/dev.kolisachint.jisuno.plist
```

The cask file attached to signed releases lists the same paths under `zap`.

On Omarchy, press **Undo** in **Settings → Omarchy** first. Then delete the `jisuno` program,
`~/.local/share/jisuno`, `~/.local/state/jisuno`, `~/.config/jisuno` and `~/.cache/jisuno`.
