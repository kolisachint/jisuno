# jisuno

Local, offline voice-to-text for macOS and Linux (Hyprland on Wayland). On macOS, Jisuno is a menu bar app
and a `jisuno` command. On Linux it is an app started from Hyprland, driven by key binds. Hold a key, speak,
release: the text goes into the app you were using. Hold the other key and say a command phrase: Jisuno runs
the steps you set for it. Speech recognition runs on your machine with Parakeet TDT 0.6B (ONNX), or optionally
Nemotron Speech Streaming 0.6B. **No audio leaves the machine.**

- **Dictate:** hold Right ⌥ (Right Alt on Linux), speak, release.
- **Command:** hold Right ⌘ (Right Super on Linux), say a phrase from `voice-control-config.json`, release.
- **Pause:** in a hands-free session, ⌃⌥P (Ctrl+Alt+P) pauses and resumes.

Status: v0.1, pre-release. Builds are unsigned unless a release says otherwise. Linux support is new and
Hyprland-only (see [Linux (Omarchy / Hyprland)](#linux-omarchy--hyprland)).

## Install

**Menu bar app (macOS 13 or later):**

- Download the Jisuno zip from [Releases](../../releases), unzip it, and move `Jisuno.app` to `/Applications`.
  The zip is universal (Apple silicon and Intel).
- There is no Homebrew tap yet. The cask file (`jisuno.rb`) is attached to signed releases; install from the zip.

**Linux app (Hyprland, x86_64 and aarch64, e.g. Omarchy on Asahi or Apple silicon):**

Each release attaches `jisuno-app-<version>-<target>.tar.gz` for `x86_64-unknown-linux-gnu` and
`aarch64-unknown-linux-gnu`. Extract it, put `jisuno` on `PATH`, then write the binds:

```bash
tar -xzf jisuno-app-<version>-<target>.tar.gz
install -m755 jisuno ~/.local/bin/
jisuno setup hyprland        # then add the printed source line to hyprland.conf
jisuno app                   # or turn on Launch at login in Settings
```

On Arch (Omarchy) the runtime libraries and tools are:
`pacman -S alsa-lib libxkbcommon wayland vulkan-icd-loader fontconfig freetype2 dbus wtype wl-clipboard`.
See [Linux (Omarchy / Hyprland)](#linux-omarchy--hyprland).

**Command line only (macOS and Linux):**

Each release also attaches `jisuno-<version>-<target>.tar.gz` for the CLI alone, for `aarch64-apple-darwin`,
`x86_64-apple-darwin`, `aarch64-unknown-linux-gnu` and `x86_64-unknown-linux-gnu`. Or from crates.io:

```bash
cargo install jisuno        # from crates.io; no menu bar app, no Linux app
```

**From source (macOS):**

```bash
cargo build --release -p jisuno --features app                          # the app binary
packaging/bundle.sh --version 0.1.0 --arch arm64 --out target/packaging # Jisuno.app, unsigned
```

`bundle.sh` builds its own binaries. Its default `--arch universal` needs both Rust Apple targets.

**From source (Linux app):** see [Linux (Omarchy / Hyprland)](#linux-omarchy--hyprland).

## Usage

1. Open Jisuno (macOS) or start it from Hyprland (Linux). On macOS the Welcome window asks for Microphone,
   Accessibility and Input Monitoring, and offers the model download (about 650 MB).
2. Hold **Right ⌥**, speak, release. The text is inserted into the focused app.
3. Hold **Right ⌘**, say "open settings", release. Jisuno runs the command.

The command line:

```bash
jisuno transcribe                     # speak; prints the text after silence
jisuno transcribe --wav recording.wav # transcribe a file
jisuno transcribe --wav recording.wav --model nemotron-speech-streaming-en-0.6b-int8 --latency-ms 560
jisuno models                         # list models and whether they are installed
jisuno models import <id> <dir>       # install a model from a local export directory
jisuno ctl status                     # ask the running app (control socket); see below
jisuno setup hyprland                 # write the Hyprland binds (Linux)
```

## Documentation

| Where | What |
|---|---|
| [User guide](docs/user/src/SUMMARY.md) | Install, Linux setup, permissions, dictation, voice commands, settings, config files, agents, FAQ |
| [Developer guide](docs/dev/src/SUMMARY.md) | Architecture, building, testing, performance, protocols, release, decisions |
| [Design record](docs/design/README.md) | Signed-off design, decisions in [`jisuno.md`](docs/design/jisuno.md) §10 (later rounds win) |
| [PERF.md](crates/jisuno-asr/PERF.md) | Measured latency and memory, with method and rejected experiments |
| [Docs index](docs/README.md) | All documentation in one place |

Agent and release references: [`AGENTS.md`](AGENTS.md), [`ci/README.md`](ci/README.md),
[`packaging/README.md`](packaging/README.md), [`scripts/nemotron/README.md`](scripts/nemotron/README.md).

## Models

| Model | Id | Size | Languages | Mode |
|---|---|---|---|---|
| Nemotron Speech Streaming 0.6B int8 (app default) | `nemotron-speech-streaming-en-0.6b-int8` | about 1.0 GB | English | cache-aware streaming |
| Parakeet TDT 0.6B v3 int8 (fallback, CLI default) | `parakeet-tdt-0.6b-v3-int8` | about 650 MB | multilingual (25 European languages) | pause-split streaming |
| Parakeet TDT 0.6B v2 int8 (optional) | `parakeet-tdt-0.6b-v2-int8` | about 630 MB | English | pause-split streaming |

The app defaults to Nemotron. When the chosen model is not downloaded or fails to load and
Parakeet v3 is installed, the app uses Parakeet v3 for that run and says so in the HUD. The
`transcribe`, `serve` and `setup` commands still default to Parakeet v3.

Nemotron streams chunk by chunk. Pick the chunk size with `--latency-ms` (80, 160, 560 or 1120; the
default is **560 ms**). Smaller chunks show words sooner and cost more encoder time. Only
the graph for the chosen size is loaded. It downloads from the `models-nemotron-v1` release, or
export it with `scripts/nemotron/export.py` and run
`jisuno models import nemotron-speech-streaming-en-0.6b-int8 <export>/int8`.
Its weights are under the NVIDIA Open Model License.

Models live in `~/Library/Application Support/jisuno/models/` on macOS and `~/.local/share/jisuno/models/`
on Linux (`JISUNO_MODELS_DIR` overrides both). Downloads are resumable and hash-verified. Weights are NVIDIA's,
under CC-BY-4.0 for Parakeet ([MODELS_NOTICE.md](MODELS_NOTICE.md)). See [Models](docs/user/src/models.md).

## HUD

The HUD is a dark pill. The left orb shows the state, then a 13-bar level meter, a label and, when known, a
confidence badge (for example `98%`).

| State | Orb and label |
|---|---|
| Listening, dictate | violet orb, `Dictate` (hands-free: `hands-free`) |
| Listening, command | cyan orb, `Command` |
| Paused | amber ring and pause glyph, `Paused` (hands-free only) |
| Processing | blue ring, `Processing…` |
| Done, inserted, ran | green check |
| Error, cancelled | red ring with `!` or `×` |

Live text appears under the pill as words are confirmed. Words below the medium confidence band are underlined.
Set `hud_confidence` to `false` to hide the badge and the underline. Hands-free sessions show pause and stop
buttons (on macOS and Linux). On Linux the HUD is a layer-shell overlay.

## Linux (Omarchy / Hyprland)

Linux support targets Hyprland on Wayland (Omarchy is Hyprland). Other compositors are not supported. Keys come
from Hyprland, not from a global key tap, so the binds are written to a Hyprland config file.

**Runtime tools** (on `PATH`):

- `wtype` (text insertion; typing), `wl-clipboard` (`wl-copy`, `wl-paste`; paste mode).
- `ydotool` is a fallback for typing when `wtype` is missing.
- Mic capture needs ALSA at build time: `libasound2-dev`.

**Prebuilt:** each release attaches `jisuno-app-<version>-<target>.tar.gz` for x86_64 and aarch64 (see
[Install](#install)). Extract it and put `jisuno` on `PATH`; the runtime libraries are listed there.

**Source build** (x86_64 or aarch64). The app needs the GPUI Linux dependencies:

```bash
sudo apt-get install -y libasound2-dev pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb-randr0-dev libxcb-xkb-dev libx11-dev libx11-xcb-dev libvulkan-dev \
  libfontconfig-dev libfreetype-dev libdbus-1-dev
cargo install --path crates/jisuno --features app
```

**Hyprland binds.** Generate the binds from `keybindings.json`, then source the file:

```bash
jisuno setup hyprland
# prints:  source = ~/.config/hypr/jisuno.conf
```

Add the printed `source = …` line to `~/.config/hypr/hyprland.conf`. Jisuno writes `~/.config/hypr/jisuno.conf`
and never edits `hyprland.conf`. Right Alt, Right Super and ⌃⌥P map to the Hyprland binds that run
`jisuno ctl <action>`. Esc and Return are bound only while a session or confirm prompt is open.

**Control CLI.** `jisuno ctl` sends one command to the running app over its socket
(`$XDG_RUNTIME_DIR/jisuno/jisuno.sock`): `dictate-start`, `dictate-stop`, `command-start`, `command-stop`,
`toggle`, `pause`, `cancel`, `confirm`, `settings`, `menu`, `warm`, `unload`, and `status [--waybar]`.

**Waybar.** Add a custom module to the waybar config. `jisuno ctl status --waybar` prints one line of JSON
(`text`, `tooltip`, `class`) and exits 0 even when the app is not running. The app sends `SIGRTMIN+8` after
each state change, so `signal: 8` refreshes the module:

```jsonc
"custom/jisuno": {
  "exec": "jisuno ctl status --waybar",
  "return-type": "json",
  "signal": 8,
  "on-click": "jisuno ctl menu",
  "tooltip": true
}
```

Add `"custom/jisuno"` to `modules-right` in the waybar config and restart waybar.

**Autostart.** The login item writes `~/.config/autostart/jisuno.desktop` (`login_item` in Settings → General).
Settings and Welcome are normal windows. The popover is a layer-shell panel under waybar.

## Performance

Measured on a MacBook Air M1 with 8 GB RAM, release build, warm model. Full method in
[`PERF.md`](crates/jisuno-asr/PERF.md).

| Measure | Result | Target |
|---|---|---|
| Key-up → text, speech with pauses (streaming) | 21–22 ms | ≤ 150 ms |
| Key-up → text, 5.8 s with no pause | about 160 ms | ≤ 150 ms (not met) |
| Warm decode, 5 s clip | about 380 ms | ≤ 100 ms (not met) |
| Cold load | about 1.2 s | ≤ 1.5 s |
| Memory, model loaded (helper process) | about 1.1 GB | < 1.2 GB |
| Memory, model unloaded (app) | 32–39 MB | < 60 MB |

Parakeet v3 against Nemotron on Linux x86_64 (4-core Xeon 2.3 GHz, idle, median of 3, 5 s clip streamed
at real time). M1 numbers for Nemotron are pending; `scripts/bench-m1.sh` produces them.

| Model | Key-up → text | First partial | Cold load | Memory (warm) | WER (6 clips) |
|---|---|---|---|---|---|
| Parakeet v3 (default) | 208 ms | none in 5 s | 1.7 s | 999 MiB | 0.024 |
| Parakeet v2 | 222 ms | none in 5 s | 2.0 s | 1014 MiB | 0.019 |
| Nemotron 80 ms | 141 ms | 0.8 s | 1.8 s | 656 MiB | 0.021 |
| Nemotron 160 ms | 141 ms | 0.8 s | 1.4 s | 656 MiB | 0.021 |
| Nemotron 560 ms (its default) | 76 ms | 0.7 s | 1.6 s | 668 MiB | 0.015 |
| Nemotron 1120 ms | 94 ms | 1.3 s | 1.5 s | 663 MiB | 0.021 |

The model unloads after 10 minutes without use by default, which returns its memory to the system.

## Environment variables

| Variable | Meaning |
|---|---|
| `JISUNO_MODEL` | Model id for `transcribe` and `serve`. Default `parakeet-tdt-0.6b-v3-int8`. |
| `JISUNO_MODELS_DIR` | Model folder (all commands). |
| `JISUNO_CONFIG_DIR` | Config folder for the app and `control`. Default `~/.config/jisuno`. |
| `JISUNO_SILENCE_MS` | Trailing silence before a capture ends (`transcribe`, `serve`). Default `600`. |
| `JISUNO_PARTIAL_MS` | Minimum gap between `PARTIAL` lines in `serve`. Default `400`. `0` turns partials off. |
| `JISUNO_LOG_TEXT` | `1` writes dictated and partial text to the logs. Default: counts only. |
| `SSL_CERT_FILE` | PEM bundle of extra trusted CA certificates for downloads. |
| `JISUNO_BIN` | Path to the `jisuno` binary, for the hoocode TUI. |

Full list and config files: [Config files](docs/user/src/config-files.md).

## Output protocol

The CLI writes the line protocol to stdout: `STATUS`, `SEGMENT`, `DONE`, `ERROR`, and for `serve` also
`READY`, `LEVEL`, `PARTIAL`, `PHASE` and `FINAL`. The protocol is unchanged by the Nemotron and Linux work.
See [Protocols](docs/dev/src/protocols.md).

## Privacy

- Recognition is local. Audio is not sent anywhere and is not written to disk.
- No telemetry and no update check. The only network use is downloading a model.
- Recent (the last 5 results) is kept in memory and is gone when you quit.
- Logs hold counts, not speech, unless `JISUNO_LOG_TEXT=1`.

## Status

The macOS app, the CLI, voice commands, the release workflow, and the Linux (Hyprland) app are implemented.
Known gaps between the design and the code are listed in
[Decisions](docs/dev/src/decisions.md#known-differences-between-design-and-code).

## Related

- **[hoocode](https://github.com/kolisachint/hoocode)**: deterministic terminal coding agent (TypeScript, on npm).
  Its push-to-talk uses `jisuno serve`: see [Use from a TUI](docs/user/src/tui.md).
- **[embeddingsearchtools](https://github.com/kolisachint/embeddingsearchtools)**: semantic and BM25 retrieval (Rust).
- **[webtools](https://github.com/kolisachint/webtools)**: token-efficient web fetch and search (Rust).

Built by [Sachin Koli](https://kolisachint.github.io). License: MIT.
