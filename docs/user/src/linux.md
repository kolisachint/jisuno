# Linux (Omarchy / Hyprland)

Jisuno runs on Omarchy and on plain Hyprland. Other compositors are not supported. Prebuilt binaries are released for both
x86_64 and aarch64 (for example Omarchy on Asahi or Apple silicon).

The short version on Omarchy: install it, start it, press **Connect** in Setup, hold Right Alt and speak.

Differences from macOS:

- Hyprland owns the keys. Jisuno connects itself to them with one button (section 4).
- Text goes in by typing (`wtype`), or by paste (`wl-clipboard`) if you choose it.
- The overlay shows at the top of the screen. Hyprland does not tell where the text cursor is.
- Linux asks for no permissions.

## 1. Tools

| Tool | Why | Install |
|---|---|---|
| `wtype` | types text and presses the paste keys | your package manager (Omarchy has it) |
| `wl-clipboard` (`wl-copy`, `wl-paste`) | paste mode and copying from Recent | your package manager (Omarchy has it) |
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
jisuno app      # start the app, and turn on Start at login in it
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

Models are stored in `~/.local/share/jisuno/models/`. Setup downloads the one you
choose. See [Models](models.md).

## 4. The dictation key

### Omarchy

Omarchy gives Right Alt to one dictation tool at a time. Press **Connect** in Setup (or in the panel, or run
`jisuno setup hyprland`). No password. Jisuno then:

1. writes `~/.local/bin/omarchy-dictation-jisuno`, the program Omarchy runs for its dictation key,
2. writes `~/.config/jisuno/shortcuts.lua` with the other keys; it also releases Alt+Space, because Jisuno has no
   toggle,
3. makes itself Omarchy's dictation tool with `omarchy-dictation-use`, and reloads Hyprland,
4. adds its item to the bar (section 5).

**Undo**, in Setup and in **Settings → Omarchy**, gives the key back to the tool that had it and removes these files.
`jisuno setup hyprland --undo` does the same. If you choose another dictation tool in Omarchy later, Jisuno's panel
says who has the key and offers to take it back.

### Plain Hyprland

Press **Connect** in Setup, or run `jisuno setup hyprland`. Jisuno writes `~/.config/hypr/jisuno.conf` and loads it. To
keep the key after a restart, add the line that it shows to `~/.config/hypr/hyprland.conf`:

```
source = ~/.config/hypr/jisuno.conf
```

Jisuno never edits `hyprland.conf`.

### The keys

| Key | Action |
|---|---|
| Right Alt (hold) | dictate |
| Esc, while Jisuno listens | cancel |
| Ctrl+Alt+W | load the model ahead of time |
| Ctrl+Alt+, | open Settings |

They come from `keybindings.json`. When you save that file, and after an update, Jisuno writes its Hyprland file again
and reloads Hyprland.

Jisuno adds the Esc bind when it starts to listen and removes it afterwards. Hyprland then removes every bind on plain
Esc, so a bind of your own on it is gone until the next `hyprctl reload`.

## 5. The bar

### Omarchy

Connect adds a Jisuno item to the bar, made with Omarchy's own panel parts.

| Action | What happens |
|---|---|
| Left click | opens the panel: the state, what is missing, your last five dictations, the model, Settings and Quit |
| Right click | opens the menu, with **Quit Jisuno** as its last row |
| Click again, Esc, or a click outside | closes it |

| Icon | Meaning |
|---|---|
| Wave | ready |
| Pale wave | the model is not in memory; it loads when you speak |
| Wave in a violet circle | listening |
| Turning ring | working on your words, or loading |
| Orange dot | needs you: open the panel |
| Very pale wave | not running; the panel has a Start button |

To move or hide it, use Omarchy's bar settings. It is the plugin `jisuno` in `~/.config/omarchy/plugins/`.

### Waybar

Add a custom module:

```jsonc
"custom/jisuno": {
  "exec": "jisuno ctl status --waybar",
  "return-type": "json",
  "signal": 8,
  "on-click": "jisuno ctl menu",
  "on-click-right": "jisuno ctl settings",
  "tooltip": true
}
```

Add `"custom/jisuno"` to `modules-right` and restart Waybar. The text is one icon that never changes its width. The
state is in `class`: `ready`, `unloaded`, `listening` or `working`, with `attention` when Jisuno needs you, and `off`
when it is not running. Style them in CSS, for example `#custom-jisuno.listening { color: #a78bfa; }`.

The app writes this JSON to `$XDG_RUNTIME_DIR/jisuno/status.json` on every change and sends `SIGRTMIN+8` to Waybar. The
file never holds dictated text.

## 6. Start at login and the app launcher

Turn on **Start at login** in **Settings → General**. Jisuno writes `~/.config/autostart/jisuno.desktop`, which Omarchy
uses.

For an app launcher, start it with `--settings`, so that a window opens:

```ini
[Desktop Entry]
Type=Application
Name=Jisuno
Exec=jisuno app --settings
Terminal=false
```

When Jisuno already runs, `jisuno app` opens its Settings.

## 7. Troubleshooting

- **Nothing happens when you hold the key.** Open the panel. If the key is not connected, it says so and has the
  button. On Omarchy, `omarchy-default-dictation` should print `jisuno`.
- **The text does not go in.** It is in Recent, in the panel. Check that `wtype` is installed.
- **The first letter is lost.** Set **Insert by** to **Paste** in Settings.
- **The overlay does not show.** Check **Position** in Settings. `Off` hides it.
- **`jisuno ctl` says that Jisuno is not running.** Start it, or check that `XDG_RUNTIME_DIR` is the same in both
  places.
- **`jisuno-serve-daemon` from an older setup.** The app replaces it. Stop it with
  `systemctl --user disable --now jisuno-serve.service`, because both keep a model in memory.
