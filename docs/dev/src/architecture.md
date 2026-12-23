# Architecture

## Crate map

| Crate | Responsibility | Depends on (internal) | Builds on |
|---|---|---|---|
| `jisuno` | Binary. CLI subcommands (including `ctl` and `setup hyprland`), the app (feature `app`, macOS and Linux), the hidden `asr-worker` entry, the control socket server. | `jisuno-asr`, `jisuno-audio`, `jisuno-logic`; with `app`: `jisuno-platform`, `jisuno-ui` | macOS and Linux (app); any (CLI) |
| `jisuno-logic` | Pure logic: hold state machine, keybindings, settings, Hyprland and Omarchy file text, VAD, stdout protocol. | none | all, tested on Linux |
| `jisuno-audio` | Mono downmix, anti-aliased resample to 16 kHz, streaming resampler, WAV load, mic capture (`cpal`, feature `mic`), start/stop/cancel tones. | none | all (`mic` needs ALSA on Linux) |
| `jisuno-asr` | `AsrSession` trait (one interface for both model families: `transcribe/mod.rs`). Parakeet ONNX decode with pause-split streaming (`parakeet.rs`). Nemotron cache-aware streaming (`nemotron/`: streaming mel, chunker, RNNT decode). Model registry, resumable downloads, TLS trust, helper process (`worker/`). | `jisuno-logic` | all |
| `jisuno-platform` | macOS glue: event tap (`keys`), text insert, frontmost app, permissions, Secure Input, status item, login item, overlay placement. Linux (Hyprland) backends: `hyprctl.rs` (JSON queries and binds), `omarchy.rs` (dictation switch, bar), `linux_status.rs` (`status.json` for the bar), Linux insert (`wtype`, `wl-clipboard`). Other OSes are stubs. | `jisuno-logic` | macOS, Linux (Hyprland) |
| `jisuno-ui` | GPUI views and view models: overlay (`hud_*`), panel (`popover_*`), Setup (`setup_*`), Settings (`settings_*`), shared `components.rs`, `icons.rs` and theme tokens (`tokens.rs`). Layer-shell overlay window on Linux (`hud_layer.rs`). | `jisuno-logic` | macOS and Linux (GPUI) |
| `jisuno-bench` | Latency, memory and WER harness. Binary `jisuno-bench`, `publish = false`. Shipped inside `Jisuno.app`. | `jisuno-asr`, `jisuno-audio` (no `mic`) | all |

The file-level layout of each crate is in [`AGENTS.md`](../../../AGENTS.md) (repo map) and in the
`//!` module docs. The design target layout is `docs/design/jisuno.md` §2.

## Dependencies

```
jisuno                         binary: CLI, menu bar app, hidden asr-worker
├── jisuno-logic               pure core; no internal dependencies
├── jisuno-asr ──────────────> jisuno-logic
├── jisuno-audio               no internal dependencies
├── jisuno-platform  [app] ──> jisuno-logic
└── jisuno-ui        [app] ──> jisuno-logic

jisuno-bench ──> jisuno-asr, jisuno-audio (default features off)
```

Rule: anything that can be pure goes into `jisuno-logic` so it is tested on Linux. macOS-only code
stays behind `cfg(target_os = "macos")` and returns an error or a stub elsewhere.

## App runtime

`jisuno::app::run` (`crates/jisuno/src/app/mod.rs`) starts the app. Its threads and processes:

| Thread or process | Started by | Owns | Talks to the tick via |
|---|---|---|---|
| Main thread: GPUI run loop, 20 ms tick | `app::run`; tick in `app/pipeline.rs` (`tick`) | `AppState`, the `HoldMachine`, the overlay, the panel, Setup and Settings, the status item | channels drained every tick |
| Event tap thread | `KeyTap::start` (`jisuno-platform/src/keys.rs`) | the CGEvent tap and its CFRunLoop | `KeyEvent` over `mpsc`; a `should_capture` callback reads the machine |
| Model worker thread | `worker::spawn` (`app/worker.rs`), respawned by `app/model.rs` | the `AsrWorker` client, with reader and writer threads (`jisuno-asr/src/worker/client.rs`) | `ToWorker` and `FromWorker` over `mpsc` |
| Helper process `jisuno asr-worker` | `AsrWorker::spawn` (`worker/client.rs`) | the ONNX sessions, so all model memory | framed stdin and stdout (`worker/frame.rs`) |
| Mic callback | `cpal` (`jisuno-audio/src/mic.rs`) | the input stream | native-rate chunks; drained by `drain_mic` |
| Config watcher | `watch::spawn_watcher` (`watch.rs`), 500 ms poll | mtime and size per file | changed paths; re-parsed on the tick |
| Control socket | `socket::start` (`app/socket.rs`): one listener thread, one thread per connection | the Unix socket | a `SocketSnapshot` refreshed on each tick; everything else as `HookRequest` |
| Access check (Linux) | `app/access.rs`, every second with a window open, else every 15 s | `hyprctl` and Omarchy helpers, Connect, Undo | `AccessEvent` |
| Short-lived threads | model download (`app/model.rs`), bench child (`app/bench.rs`), tones (`jisuno-audio/src/tones.rs`), clipboard restore (`jisuno-platform/src/insert.rs`), microphone question (`app/access.rs`) | one task each | a channel or nothing |

Rule: the tick never blocks. Model loads, finishes and partials run on the worker thread. `push` to the helper goes through a bounded queue.

### Dictation: key-down to insert

1. **Key-down.** The tap sees Right ⌥ and sends `KeyEvent::HoldDown`. On the next tick, `drain_tap`
   turns it into `Input::HoldDown` for the `HoldMachine`. On Linux, the Hyprland bind runs
   `jisuno ctl dictate-start`, which arrives as a `HookRequest`.
2. **Machine effects.** On a warm model the machine returns `OpenMic`. On a cold model it also returns
   `StartModelLoad`. `exec_effects` runs them.
3. **Mic open.** `open_mic` captures the insert target (the frontmost app at key-down), starts the mic,
   and sends `ToWorker::Begin` when the model is warm. If the model is cold, the stream id is reserved
   and starts when the load lands (`flush_cold_stream`).
4. **Streaming.** `drain_mic` resamples each chunk to 16 kHz and sends `ToWorker::Push`. The helper cuts
   the audio at pauses and decodes each segment while the key is held (see [Streaming](#streaming)).
   `poll_partials` asks for a `PARTIAL` every 400 ms (100 ms with Nemotron) while `settings.partials` is on.
   Partial text is the finished segments so far (no re-decode).
5. **Key-up.** The tap sends `HoldUp`. The machine returns `Transcribe { id }` (a release under
   150 ms returns `CloseMic { discard: true }` instead). `begin_transcribe` sends `ToWorker::Finish`
   with the stream id and, on the cold path, the whole clip as fallback.
6. **Decode.** The helper decodes the tail after the last cut and returns `FINAL` (`REP_FINAL`). The
   worker thread forwards it as `FromWorker::Transcript`.
7. **Insert.** `on_transcript` calls `insert_text` (`pipeline.rs`). It adds a leading space when the
   previous insert went to the same app less than 60 s ago and did not end in whitespace. It pastes
   (`jisuno-platform/src/insert.rs`: clipboard saved and restored) or types (`InsertMode::Type`),
   depending on `insert` and `insert_type_apps`.
   If the target app is gone, the text goes to Recent with `not inserted`, and the overlay
   says so.

### Access: what is missing, and its button

`Access` (`app/access.rs`) keeps a list of `Need`s (`jisuno-ui/src/status_model.rs`). `Status`
(`app/status.rs`) carries it to every surface: the bar icon, the panel, Setup, Settings and the overlay. So
they never disagree. A button sends its `Fix`, and `perform_fix` is the only place that asks the system for
anything.

- **Nothing is asked at launch.** Only a press of a button asks.
- **What works is not asked for again.** On macOS a running key tap is the proof that Accessibility is on. On
  Linux a `dictate-start` on the socket proves that the key works, and `saved_state.rs` remembers it.
- On macOS the panel opens once when access that was there is gone, for example after an update.
- When Accessibility goes off under a running tap, the tap stops at once: macOS can stop taking input
  otherwise.

### The windows

The panel, Setup and Settings are a `Screen` (`app/screen.rs`): a model that can draw itself. The tick builds a
new model from live state every 50 ms while a window is open and redraws when it differs. A view sends
intents over a channel; it never changes state itself.

On Omarchy the bar item is a plugin in QML (`crates/jisuno/omarchy-plugin`), made with Omarchy's own panel
parts. It watches `status.json` and calls `jisuno ctl`. Dictated text is never in that file: the plugin asks
for it with `jisuno ctl recent`.

## Hold state machine

`crates/jisuno-logic/src/hold.rs` is pure. Time is passed in as milliseconds, so the tests are
deterministic. Its rules come from `docs/design/keybindings.md` §4 and §5.

| State | Entered when | Leaves on |
|---|---|---|
| `Idle` | start, after any finish | hold key down |
| `Pending` | hold key down, under 150 ms (mic open, no HUD) | release (tap, discard) or 150 ms (`Listening`) |
| `Listening` | hold passed 150 ms (HUD shown) | release (`Transcribing`), other key (discard), Esc (discard), 2 min cap |
| `Transcribing` | `Transcribe` handed to the host | `TranscriptReady` or its timeout |

Rules that the machine enforces:

- A hold counts only if no other key is pressed during it (`Input::OtherKeyDown`).
- Esc is captured only in `Listening`. `HoldMachine::captures_escape` decides, and the tap's `should_capture`
  callback asks it before the key is swallowed.
- The dictation cap is `dictation_limit_s` (default 120). The last 15 s are counted down.

## Model lifecycle

```
unloaded ──(hold key, ⌃⌥W, model.warm, at_login)──> loading ──> warm
   ^                                                                      │
   └──────── unload (idle timer, model.unload, jisuno model unload) ──────┘
```

- `unloaded` means no helper process. Memory of the app is about 32 to 39 MB (design round 9).
- `loading` starts the helper and sends `LOAD`. A hold that starts a cold load records audio and
  streams it once the load lands.
- `warm` means the helper is running with the ONNX sessions loaded.
- Unload is refused while the mic is open or a transcription is pending (`can_unload`). The socket
  returns `busy` in that case.
- The idle timer (`poll_idle_unload`) uses `unload_after_idle_min` (default 10; 0 = never).
- A helper crash sets the model to unloaded, says so on the overlay,
  and the next hold starts a new helper. A failed worker thread is respawned, and the utterance is
  re-driven from its fallback audio.

Why a helper process: unloading exits the child, so the OS returns all model memory (design round 9,
`PERF.md` "Experiment: helper process").

## Streaming

The app streams while the key is held. `jisuno-asr/src/transcribe/parakeet.rs` (`StreamConfig`) cuts the
audio:

- A pause of 0.5 s, after at least 1.0 s of speech since the last cut, cuts the audio. The cut is in the
  middle of the pause.
- After 8 s without a cut, the audio is cut at the lowest-energy 20 ms frame of the last 2 s.
- Energy gate: 20 ms frames, speech above 0.02 RMS, silence below 0.01 RMS.
- Each segment is decoded on a background thread with a fresh predictor state. No state crosses a cut.
- `PARTIAL` returns the joined finished segments. It does not re-decode. Partials therefore appear as
  segments finish, at pauses.
- `FINAL` decodes only the tail after the last cut.

`transcribe` and `serve` do not use the helper. `transcribe` decodes the whole clip at the end. `serve`
re-decodes the audio so far for each `PARTIAL` (see [Protocols](protocols.md)).

## Config files and hot reload

- Three files in `~/.config/jisuno/` (`JISUNO_CONFIG_DIR` overrides). First run writes them with every
  key set to its default, plus the schemas.
- `watch.rs` polls mtime and size every 500 ms. A change is re-parsed on the tick.
- A file with a mistake is not used: what was live stays, or the defaults at launch. The overlay shows it once,
  Settings shows it until it is fixed (`config_errors`).
- If the event tap cannot be restarted with a new `keybindings.json`, the old tap stays.
- Timing changes (dictation limit) wait until the machine is `Idle` (`apply_when_idle`).
- An unknown key rejects the whole file. Keys that older versions wrote are skipped (`REMOVED_KEYS`,
  `REMOVED_COMMANDS`).

## Where to start

| To change | Start at |
|---|---|
| Hold timing or key rules | `jisuno-logic/src/hold.rs`, `docs/design/keybindings.md` |
| Key spelling, reserved keys | `jisuno-logic/src/keybindings.rs` |
| Settings keys | `jisuno-logic/src/settings.rs`, `defaults/settings.json`, `schemas/settings.schema.json` |
| A permission or its button | `jisuno-ui/src/status_model.rs` (words), `jisuno/src/app/access.rs` |
| The Omarchy connection or bar item | `jisuno/src/hyprland_setup.rs`, `jisuno/omarchy-plugin/` |
| Decode, model files | `jisuno-asr/src/transcribe/parakeet.rs`, `setup.rs`, `download.rs` |
| Helper protocol | `jisuno-asr/src/worker/` and [Protocols](protocols.md) |
| Overlay text | `jisuno-ui/src/hud_model.rs` (copy), `hud_view.rs` (layout) |
| Control socket | `jisuno/src/app/socket.rs`, `jisuno/src/ipc.rs` |
| CLI flags | `jisuno/src/cli.rs` |
