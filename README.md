# jisuno

A dictation tool for macOS and Linux (Omarchy and Hyprland). It is local and offline.

**Hold Right ⌥ (Right Alt on Linux), speak, let go.** The text goes in at the cursor. Esc cancels. That is all of it:
no voice commands, no hands-free mode.

- The words show while you speak. White words are sure, yellow ones slightly unsure, red ones very unsure.
- Speech recognition runs on your machine, with Nemotron Speech Streaming 0.6B or Parakeet TDT 0.6B (ONNX).
  **No audio leaves it.**
- On macOS it lives in the menu bar. On Omarchy it has an item in the bar.
- `jisuno` is also a command: it transcribes files, and serves speech-to-text to a TUI.

Releases are not signed with a Developer ID unless a release says otherwise.

## Install

**Menu bar app (macOS 13 or later):**

- Download the Jisuno zip from [Releases](../../releases), unzip it, and move `Jisuno.app` to `/Applications`.
  The zip is universal (Apple silicon and Intel).
- There is no Homebrew tap yet. The cask file (`jisuno.rb`) is attached to signed releases; install from the zip.

**Linux app (Hyprland, x86_64 and aarch64, e.g. Omarchy on Asahi or Apple silicon):**

Each release attaches `jisuno-app-<version>-<target>.tar.gz` for `x86_64-unknown-linux-gnu` and
`aarch64-unknown-linux-gnu`. Extract it, put `jisuno` on `PATH` and start it:

```bash
tar -xzf jisuno-app-<version>-<target>.tar.gz
install -m755 jisuno ~/.local/bin/
jisuno app
```

Setup opens. Press **Connect** there, and Right Alt goes to Jisuno.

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

1. Open Jisuno. The Setup window goes one step at a time: the speech model (about 1 GB), the two macOS permissions
   (Microphone and Accessibility) or the dictation key on Linux, then a box to try it in.
2. Hold **Right ⌥** (Right Alt), speak, let go.

The command line:

```bash
jisuno transcribe                     # speak; prints the text after silence
jisuno transcribe --wav recording.wav # transcribe a file
jisuno transcribe --wav recording.wav --model nemotron-speech-streaming-en-0.6b-int8 --latency-ms 560
jisuno models                         # list models and whether they are installed
jisuno models import <id> <dir>       # install a model from a local export directory
jisuno ctl status                     # ask the running app (control socket); see below
jisuno setup hyprland                 # connect the dictation key (Linux); --undo gives it back
```

## Documentation

| Where | What |
|---|---|
| [User guide](docs/user/src/SUMMARY.md) | Install, Linux setup, permissions, dictation, settings, config files, scripts, FAQ |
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
Parakeet v3 is installed, the app uses Parakeet v3 for that run and says so. The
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

## Linux (Omarchy / Hyprland)

Setup has a **Connect** button. On Omarchy it makes Jisuno the dictation tool, so Right Alt goes to it, and adds the
Jisuno item to the bar: left click for the panel, right click for the menu, Quit as its last row. **Undo** gives the
key back to the tool that had it. On plain Hyprland it writes `~/.config/hypr/jisuno.conf` and shows the one `source`
line to add. There is a Waybar module as well. Other compositors are not supported.

Text goes in with `wtype`; `wl-clipboard` is needed for paste mode and for copying from Recent. Omarchy has both.

**Source build** (x86_64 or aarch64). The app needs the GPUI Linux dependencies:

```bash
sudo apt-get install -y libasound2-dev pkg-config libxkbcommon-dev libxkbcommon-x11-dev \
  libwayland-dev libxcb1-dev libxcb-render0-dev libxcb-shape0-dev libxcb-xfixes0-dev \
  libxcb-randr0-dev libxcb-xkb-dev libx11-dev libx11-xcb-dev libvulkan-dev \
  libfontconfig-dev libfreetype-dev libdbus-1-dev
cargo install --path crates/jisuno --features app
```

Details, Waybar and troubleshooting: [Linux](docs/user/src/linux.md). `jisuno ctl` controls the running app from
scripts: [Control from scripts and agents](docs/user/src/agents.md).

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
| `JISUNO_CONFIG_DIR` | Config folder for the app. Default `~/.config/jisuno`. |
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
- Recent (the last five dictations) is kept in memory and is gone when you quit.
- Logs hold counts, not speech, unless `JISUNO_LOG_TEXT=1`.

## Status

The macOS app, the Linux (Hyprland) app, the CLI and the release workflow are implemented.
Known gaps between the design and the code are listed in
[Decisions](docs/dev/src/decisions.md#known-differences-between-design-and-code).

## Related

- **[hoocode](https://github.com/kolisachint/hoocode)**: deterministic terminal coding agent (TypeScript, on npm).
  Its push-to-talk uses `jisuno serve`: see [Use from a TUI](docs/user/src/tui.md).
- **[embeddingsearchtools](https://github.com/kolisachint/embeddingsearchtools)**: semantic and BM25 retrieval (Rust).
- **[webtools](https://github.com/kolisachint/webtools)**: token-efficient web fetch and search (Rust).

Built by [Sachin Koli](https://kolisachint.github.io). License: MIT.
