# Linux (Omarchy / Hyprland)

Jisuno runs on Linux as an app started from Hyprland. It targets Hyprland on Wayland; Omarchy is Hyprland,
so the steps below apply there. Other compositors are not supported. Prebuilt binaries are released for both
x86_64 and aarch64 (for example Omarchy on Asahi or Apple silicon).

Differences from macOS:

- There is no menu bar app. The status goes to Waybar. Settings and Welcome are normal windows, and the
  popover is a panel under Waybar.
- Hotkeys come from Hyprland, not from a global key tap. Jisuno writes the binds for you.
- Text goes in by typing (`wtype`) or by paste (`wl-clipboard`).
- The HUD is a layer-shell overlay named `jisuno-hud`.
- Voice commands that use the macOS Accessibility API (`ax.*`) are not available. Opening apps, switching
  workspaces, focusing windows, sending keys, shell steps and waits work.
- Secure input is never reported, so there is no lock badge.

## 1. Tools

| Tool | Why | Install |
|---|---|---|
| `wtype` | types text into the focused window | your package manager (Omarchy ships it) |
| `wl-clipboard` (`wl-copy`, `wl-paste`) | paste mode | your package manager |
| `ydotool` | fallback for typing when `wtype` is missing | optional |
| ALSA headers | mic capture, at build time | `sudo apt-get install -y libasound2-dev` |

Fonts: the Linux UI uses Inter, and key caps use JetBrains Mono. Install `fonts-inter` and
`fonts-jetbrains-mono` (or the equivalent) for the intended look. Without them the text still renders in
the fallback font.

## 2. Install

**Prebuilt (recommended).** Each release attaches `jisuno-app-<version>-<target>.tar.gz` for
`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu`, with a `.sha256` file. Extract it and put `jisuno`
on `PATH`:

```sh
tar -xzf jisuno-app-<version>-<target>.tar.gz
install -m755 jisuno ~/.local/bin/
jisuno app      # start the app, or turn on Launch at login (section 7)
```

On Arch (Omarchy) the runtime libraries are:

```sh
sudo pacman -S alsa-lib libxkbcommon wayland vulkan-icd-loader fontconfig freetype2 dbus wtype wl-clipboard
```

`wtype` and `wl-clipboard` are the text insertion tools from section 1.

**From source.** The app needs the GPUI Linux dependencies at build time:

```sh
sudo apt-get install -y libasound2-dev pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb-randr0-dev libxcb-xkb-dev libx11-dev libx11-xcb-dev libvulkan-dev \
  libfontconfig-dev libfreetype-dev libdbus-1-dev
git clone https://github.com/kolisachint/jisuno && cd jisuno
cargo install --path crates/jisuno --features app
```

`cargo install jisuno` from crates.io builds the CLI only, without the app. The CLI tarballs on the release
page (`jisuno-<version>-<target>.tar.gz`) are also CLI only.

## 3. Models

Models are stored in `~/.local/share/jisuno/models/`. Use `jisuno setup` for the default model (Parakeet v3), or
`jisuno models import` for a Nemotron export. See [Models](models.md).

## 4. Hyprland binds

Generate the binds from `keybindings.json`:

```sh
jisuno setup hyprland
```

On stock Hyprland this writes `~/.config/hypr/jisuno.conf` and prints the line to add:

```
source = ~/.config/hypr/jisuno.conf
```

Add that line to `~/.config/hypr/hyprland.conf` yourself. Jisuno never edits `hyprland.conf`.

On Omarchy (lua layout, no `hyprland.conf`) it writes `~/.config/jisuno/shortcuts.lua` instead, which Omarchy
loads itself when jisuno is the default dictation backend (`omarchy-default-dictation` prints `jisuno`).
Reload Hyprland (`hyprctl reload`) after running it. Run `jisuno setup hyprland` again after you change
`keybindings.json`. Both files say they are overwritten on each run. Run it again after upgrading too: the
stock `jisuno.conf` binds now carry a description (`bindd`), which the Hotkeys check on Hyprland 0.57+ needs.

The default binds:

| Key | Action |
|---|---|
| Right Alt (hold) | dictate: press starts, release transcribes and inserts |
| Right Super (hold) | command: press starts, release runs the phrase |
| Ctrl+Alt+Space | hands-free toggle |
| Ctrl+Alt+P | pause or resume a hands-free session |
| Ctrl+Alt+W | load the model ahead of time |
| Ctrl+Alt+, | open Settings |

Esc and Return are bound only while a session is listening or a command is waiting for confirmation. The app adds
those binds when the state starts and removes them when it ends. Ctrl+Alt+P is bound the same way while a
hands-free session is listening.

Hyprland unbinds a key completely, so a bind you have on Esc, Return or Ctrl+Alt+P is removed too when a session
ends. After the first session, re-add your own binds, for example with `hyprctl reload`.

Hold keys follow the same rules as on macOS: a hold counts only when no other key is pressed during it, and a
release under 150 ms is a tap. See [Dictation](dictation.md).

## 5. The `jisuno ctl` command

`jisuno ctl` sends one command to the running app over its socket, `$XDG_RUNTIME_DIR/jisuno/jisuno.sock` (or
`~/.local/state/jisuno/jisuno.sock` when `XDG_RUNTIME_DIR` is unset). The Hyprland binds call it. You can also call
it from scripts:

| Command | Effect |
|---|---|
| `jisuno ctl dictate-start` / `dictate-stop` | dictation press and release |
| `jisuno ctl command-start` / `command-stop` | command press and release |
| `jisuno ctl toggle` | hands-free start or stop |
| `jisuno ctl pause` | pause or resume a hands-free session |
| `jisuno ctl cancel` | Esc |
| `jisuno ctl confirm` | Return, for a pending command |
| `jisuno ctl settings` | open Settings |
| `jisuno ctl menu` | open the popover |
| `jisuno ctl warm` / `unload` | load or unload the model |
| `jisuno ctl status [--waybar]` | print the model state; `--waybar` prints one line of JSON |

The app must be running. Without it, `jisuno ctl` prints `Jisuno is not running`. `status --waybar` still
exits 0, so Waybar keeps the module.

## 6. Waybar

Add a custom module. `jisuno ctl status --waybar` prints the `status.json` the app writes, `{"text", "tooltip",
"class"}`. The app keeps that file in `$XDG_RUNTIME_DIR/jisuno/` (or `~/.local/state/jisuno/` when it is unset).
If the file is missing, the app is not running: the command then prints
`{"text":"","tooltip":"jisuno is not running","class":"off"}` and exits 0, so Waybar keeps the module. The app sends
`SIGRTMIN+8` to Waybar after each state change, so `signal: 8` refreshes the module at once:

```jsonc
"custom/jisuno": {
  "exec": "jisuno ctl status --waybar",
  "return-type": "json",
  "signal": 8,
  "on-click": "jisuno ctl menu",
  "tooltip": true
}
```

Add `"custom/jisuno"` to `modules-right` and restart Waybar. `class` is an array of CSS classes. The first is the
state: `idle`, `dictate` (text `dictating`), `command`, `loading` or `error`. `warning` is added when the app needs
attention (the text gets ` !`). `secure` is added when secure input is on (text ` (secure input)`); the Linux app
never reports secure input, so it does not appear there. `off` is the class of the not-running fallback. Style
them in Waybar's CSS, for example `#custom-jisuno.dictate { ... }`.

On Omarchy the bar is not Waybar, so this module does not apply. An Omarchy bar widget
(`bar-widget` plugin, polling `jisuno ctl status --waybar`) does not ship yet; the
Superwhisper bar panel (`superwhisper-panel` in `~/.config/omarchy/plugins`) is the closest
reference for one. Until then, the popover (`jisuno ctl menu`) is the status surface.

## 7. Start at login and the app launcher

Turn on **Launch at login** in Settings → General. Jisuno writes `~/.config/autostart/jisuno.desktop`. Omarchy
honours XDG autostart. Turning it off removes the file. The login item runs `jisuno app` and stays silent.

A desktop launcher waits for a new window and gives up after 15 seconds, so an entry that runs plain
`jisuno app` shows nothing. Start the app with `--settings` instead, which opens Settings once:

```ini
[Desktop Entry]
Type=Application
Name=Jisuno
Exec=jisuno app --settings
Terminal=false
```

On a first run (no `settings.json` yet) the Welcome window opens instead. When Jisuno is already running, any
`jisuno app` (with or without `--settings`) asks the running app to open Settings and exits 0. If that request
fails, it prints an `another Jisuno instance` error and exits 1.

## 8. Permissions

The Linux permission rows are not the macOS ones. The Welcome window and the popover show:

- **Microphone**: allowed when a default input device exists.
- **Text insertion**: allowed when `wtype` or `ydotool` is on `PATH`.
- **Hotkeys**: allowed when `hyprctl binds` lists the `jisuno ctl` binds. Until you have run
  `jisuno setup hyprland` and enabled the binds (the `source` line on stock Hyprland, a reload
  on Omarchy), it shows not allowed. The app also says
  `Hotkeys are not set up · run jisuno setup hyprland` on a notice.

## 9. Troubleshooting

- **Nothing happens on a key press.** Check the Hotkeys row. Run `hyprctl binds | grep jisuno`. If it is empty,
on stock Hyprland add the `source` line and reload; on Omarchy check that `~/.config/jisuno/shortcuts.lua`
exists, that `omarchy-default-dictation` prints `jisuno`, and that you reloaded Hyprland after writing it.
- **Text does not appear, or the first character is lost.** Check that `wtype` is installed. Jisuno waits a
  short moment before typing to let the virtual keyboard settle. If the first character still drops, use paste
  mode (`insert` = `paste` in `settings.json`).
- **The HUD does not show.** Check `hud` in `settings.json` (`off` hides it), and that the app runs on the focused
  monitor. The HUD is a layer-shell overlay, so it needs a compositor with layer-shell support (Hyprland has it).
- **`jisuno ctl` says the socket is missing.** The app is not running, or `XDG_RUNTIME_DIR` differs between your
  session and the bind. Start the app from Hyprland or from the same session.

## 10. Migrating from `jisuno-serve-daemon`

If you previously dictated through `jisuno-serve-daemon` (the `omarchy-dictation-jisuno` adapter), the app
replaces it: the model now lives in the app's `asr-worker` child instead of a separate `jisuno serve` process.
Running both doubles resident memory (about 1 GB each). Once the app binds are live (§4), stop and disable the
daemon (`systemctl --user disable --now jisuno-serve.service`) and let the app own dictation.
