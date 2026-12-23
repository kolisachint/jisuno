# Troubleshooting

The bar icon shows an orange dot when Jisuno needs you. Open the panel: it says what is missing and has the button that
fixes it. The overlay does the same for a few seconds when a dictation does not work.

## Nothing happens when you hold the key

- **The panel says that Accessibility is off (macOS).** Press **Turn on Accessibility** and turn on the switch for
  Jisuno. No restart. If the switch is already on, it belongs to an older version: remove Jisuno from the list with
  the minus button, then press the button in Jisuno again.
- **The panel says that another tool has the key (Omarchy).** Press **Use Jisuno**. See [Linux](linux.md).
- **`Key paused: <app> has a password field open` (macOS).** Close the field, or the app. Terminal does this all the
  time when **Secure Keyboard Entry** is on in its menu.
- **You press another key during the hold.** Then the hold does not count. See [Dictation](dictation.md#hold-rules).

## The text does not appear

It is in Recent, in the panel. Click it to copy it. The overlay said why:

- **`No app took the text. It is in Recent`.** The app that had the cursor was gone.
- **`Accessibility is off. The text is in Recent`** or **`wtype is missing. The text is in Recent`.** Press the button
  beside it.

## The model

**`The speech model is missing`.** Press **Download** on the overlay, in the panel or in **Settings → Model**, or run
`jisuno setup`.

**`jisuno transcribe` says `no model found for '<id>'`.** Run `jisuno setup --model <id>`. To see
what is installed, run `jisuno models`.

**The download fails or stalls.** Start it again. A partial download goes on where it stopped. If the
network uses its own certificate authority, run `jisuno setup` with `--ca-cert <file.pem>` or set `SSL_CERT_FILE`. If
`models verify <id>` reports a bad file, run `jisuno models remove <id>` and download it again. See
[Models](models.md).

**`<id> is busy (download in progress, pid N)`.** Another download is running, from the app or the
CLI. Wait for it to finish, then try again.

**The model stays in memory.** It unloads after `unload_after_idle_min` minutes without use (default
10). `jisuno ctl unload` unloads it now, unless a dictation is running.

**The first dictation is slow.** The model loads while you speak. Press `⌃⌥W` (Ctrl+Alt+W) to load it ahead of time,
or set **Settings → Model → Load** to **At login**.

## Microphone

**`No microphone found`.** Connect a microphone, or choose one in **Settings → Audio**.

**`The microphone is off for Jisuno` (macOS).** Press **Turn on**. See [Permissions](permissions.md).

**`Bluetooth mic: lower quality, more delay`.** Use the built-in microphone for better text. See
[Dictation](dictation.md#microphone).

## Settings files

**The overlay names a file and a line.** The file has a mistake, and Jisuno does not use it. Fix the line and save the
file. **Settings → Advanced** shows the same message.

**A setting has no effect.** Check its name and value in [Config files](config-files.md).

## No overlay

**Settings → General → Position** may be **Off**. Problems still show.

## The log

Jisuno writes its log to `~/Library/Logs/Jisuno/jisuno.log` on macOS and `~/.local/state/jisuno/jisuno.log` on Linux.

It holds counts, not speech. Start the app with `JISUNO_LOG_TEXT=1` to have the text in it as well. Use that only
while you look for a problem.
