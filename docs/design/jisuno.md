# Jisuno: design (v3, signed off 2026-11-26)

Status: signed off 2026-11-26 (round 6), with `keybindings.md`, `voice-control.md`, `app-ui.md` and
`prototypes/v3.html`. The UI build may start.
Last update: 2026-12-04 (round 7). Decisions are logged in §10; they win over any older text.

## 1. What Jisuno is

**Jisuno** is a voice tool for macOS (menu bar app) and Linux (Hyprland on Wayland), always one key away. It is a
separate product from
`voicetools` (no shared code, config, model storage, or release assets; it started from a copy
of that code).

- **Dictate**: hold Right ⌥, speak, release; the text lands in the focused app.
- **Command**: hold Right ⌘, say a phrase from `voice-control-config.json` ("start working",
  "focus editor", "open note standup"); Jisuno runs its steps.
- **Cue, not chrome**: a HUD at the notch (or cursor, or off) shows mode, level, live partial
  text, model loading, then a one-line result. Short tones on start/stop/cancel.
- **Local and fast**: Parakeet TDT 0.6B v3 int8 (ONNX), or the optional cache-aware Nemotron Speech
  Streaming 0.6B int8 (round 7). Loads on demand, unloads when idle.
  Target ≤ 150 ms key-up → text with a warm model (§6).
- **Files are the settings**: `settings.json`, `keybindings.json`, `theme.json`,
  `voice-control-config.json`. The Settings window is a view over them.

Platforms: the app runs on **macOS** and on **Linux with Hyprland on Wayland** (round 7, §10). Linux is not a
generic desktop target: other compositors are out of scope. The platform-independent Rust core is also tested in
CI on Linux (§3).

## 2. Repo layout (inkuno shape)

```
jisuno/
  Cargo.toml                  virtual workspace, members = ["crates/*"]
  crates/
    jisuno/                   app (GPUI): menu bar on macOS, Hyprland app on Linux; plus the CLI
                              (setup, models, transcribe, serve, control, model, ctl)
    jisuno-logic/             pure, builds anywhere: config schemas + load/validate, command
                              matcher with {slots}, step runner (actions as data), line
                              protocol, VAD state machine, latency accounting
    jisuno-asr/               AsrSession trait, parakeet (ort) and nemotron (cache-aware) families,
                              model registry + download, model lifecycle (load/unload/idle)
    jisuno-audio/             resample, downmix, WAV; mic capture (cpal) behind a feature
    jisuno-platform/          macOS: hotkey event tap, text insert, AX actions, window placement,
                              app launch, login item, permissions, status item. Linux (Hyprland):
                              hyprctl, wtype/wl-clipboard, Waybar status file
    jisuno-ui/                theme tokens, HUD pill, popover, settings cards and widgets (GPUI)
    jisuno-bench/             bench harness and fixtures runner (`jisuno-bench`, bundled in the app)
  docs/design/                this doc, keybindings.md, voice-control.md, app-ui.md,
                              prototypes/
  docs/user/                  mdBook: install, permissions, dictation, commands, config files
  packaging/                  .app bundle, entitlements, signing, notarization
```

| Today | Moves to |
|--|--|
| `main.rs` | `crates/jisuno/src/cli.rs` |
| `audio.rs`, `mic.rs` | `jisuno-audio` |
| `vad.rs`, `protocol.rs` | `jisuno-logic` |
| `transcribe/*`, `setup.rs`, `tls.rs` | `jisuno-asr` |
| `serve.rs` | `crates/jisuno` (daemon mode, same pipeline as the app) |
| `docs/hoocode-integration/` | `docs/user/src/tui.md` + `docs/user/src/tui/voice-transcribe.ts` (done) |

## 3. CI

| Job | Runner | Covers |
|--|--|--|
| fmt, clippy, test | ubuntu | `jisuno-logic`, `jisuno-asr`, `jisuno-audio` (no mic), CLI parsing |
| ASR fixtures | ubuntu | decode fixed WAVs, check transcript and WER against thresholds |
| macOS | macos (Apple silicon) | `jisuno-platform`, `jisuno-ui`, app build, bundle |
| bench | macos | records numbers as an artifact; no gating on shared runners (§6) |

Rule: anything that can be pure goes in `jisuno-logic` so it is tested on Linux. macOS jobs run
only what needs macOS.

## 4. Config files

Location `~/.config/jisuno/`. Hot-reloaded; invalid files are rejected and the last good
config stays live, with the error in the HUD and in `jisuno control validate`.

| File | Owns |
|--|--|
| `settings.json` | `model`, `model_load` (on_demand/at_login), `unload_after_idle_min`, `input_device`, `dictation_limit_s`, `hands_free_silence_ms`, partials, `insert` (paste/type) + `insert_type_apps`, `restore_clipboard`, sounds, `hud` position, login item |
| `keybindings.json` | `{"bindings": [{key, hold?, when?, command}]}` |
| `theme.json` | theme name, appearance, dictate/command accents, HUD style and latency (`app-ui.md` §5) |
| `voice-control-config.json` | `commands[]` and `workspaces{}` |

## 5. Voice control

### 5.1 Commands

```json
{"id":"move","say":["move {window} to {place}"],
 "steps":[{"do":"window.tile","window":"{window}","place":"{place}"}]}
```

- Fixed phrases, fuzzy matched (edit distance), plus `{slot}` templates. No LLM, no
  accessibility-tree traversal at runtime: the matcher only reads the config. Target < 5 ms.
- `steps` run in order. A step may name an app, window, role and title directly.
- `"confirm": true` shows the HUD prompt (Return runs, Esc or 6 s cancels). Required on any
  command with `shell.run`; validation rejects it otherwise.
- No match: HUD shows "Did you mean …" and nothing runs.
- `when: {"app": [bundle ids]}` limits a command to those frontmost apps.
- A failed step stops the command; the HUD names the step and the reason. No rollback.
- Schema, slot rules and validation errors: `voice-control.md`.

### 5.2 Actions v1

`jisuno.menu`, `jisuno.settings`, `app.open {app, arg}`, `window.focus {window}`,
`window.tile {window, place}`, `workspace.open/close {workspace}`,
`ax.press {app, role, name}`, `ax.set_value {app, role, name, value}`, `keys.send {keys}`,
`shell.run {cmd}` (confirm required), `theme.set {theme}`, `model.warm`, `model.unload`,
`wait {window|ms}`.

`ax.*` resolve one element by app + role + name at run time (a direct lookup, not a scan).

### 5.3 Agents: `jisuno control`

```
jisuno control list [--json]
jisuno control add --id mail --say "open mail" --do app.open --app Mail [--confirm]
jisuno control remove <id>
jisuno control validate
jisuno model status|warm|unload
```

The CLI validates before writing (exit 2 and nothing written on error), writes atomically, and
the app hot-reloads. A JSON Schema ships for humans editing by hand. Commands added by agents
are tagged `"agent": true` so the Settings window can show them.

## 6. Speed

Hold keys are the fast path: key-up ends the utterance, so there is no silence timeout.

| Step (warm model) | Target |
|--|--|
| Flush last audio chunk | ≤ 15 ms |
| Final decode, 5 s clip | ≤ 100 ms |
| Post-process | ≤ 2 ms |
| Insert (paste + clipboard restore) | ≤ 10 ms |
| **Key-up → text** | **≤ 150 ms** |

Cold load and memory targets are in §6.1.

Levers: incremental (chunked) encoding instead of today's re-decode-everything partials in
`serve.rs`; CoreML vs CPU execution provider measured on the reference Mac; paste instead of
typing; mic opened on key-down.

### 6.1 Measurement

`jisuno-bench` and the Settings → Performance page report: key-up → text (warm, cold),
warm decode for 2/5/15 s clips, cold load, memory warm/unloaded, idle CPU, and WER on
LibriSpeech test-clean plus an owner-recorded set. Shared CI runners record numbers only; the
reference Mac is where numbers are signed off.

Reference machine: MacBook Air M1 (MacBookAir10,1), 4 performance + 4 efficiency cores,
**8 GB RAM**, macOS 27.3. A warm model at ~1.1 GB is over 10% of that RAM, which is why
on-demand loading and idle unload are the default. The 150 ms target must hold on this machine.

Targets (round 6), on the reference Mac:

| Metric | Target |
|--|--|
| Cold load | ≤ 1.5 s |
| Memory, warm | < 1.2 GB (helper process; round 9) |
| Memory, unloaded | < 60 MB |

## 7. Model lifecycle

States: `unloaded → loading → warm → (idle) unloaded`.

- `model_load: on_demand` (default): nothing in memory at login.
- **Warm key** (`⌃⌥W`, its own binding) loads the model ahead of time.
- If a hold key is pressed while unloaded, loading starts at key-down and runs under your
  speech; the HUD shows a thin load bar. Partials start once warm. Only the part of the load
  still left at key-up adds latency.
- `unload_after_idle_min` (default 10, 0 = never) unloads after no use.

## 8. Keys (macOS defaults, all in `keybindings.json`)

| Command | Key |
|--|--|
| `voice.dictate` | hold Right ⌥ |
| `voice.command` | hold Right ⌘ |
| `model.warm` | ⌃⌥W |
| `voice.hands_free_toggle` | ⌃⌥Space |
| `voice.cancel` | Esc (when listening or confirming) |
| `voice.confirm` | Return (when confirming) |
| `jisuno.settings` | ⌃⌥, |

Right-side modifiers held alone are free on a default macOS setup; Fn/Globe stays with Apple
dictation. A hold key used as part of a chord (Right ⌘+C) must pass through untouched: a hold
only counts if no other key is pressed during it. The first hold key wins: the other hold key
pressed during a hold is ignored (it neither switches mode nor breaks the hold). Full table
and reserved keys: `keybindings.md`.

## 9. Permissions

Microphone, Accessibility (insert, AX actions, window placement), Input Monitoring (event tap).
First run checks each one live and links to the right System Settings pane. First run also
writes all four config files in full (every key with its default) and offers the model
download (~650 MB). Error states (no mic, permission revoked, model missing, invalid config,
secure input, focus lost) are specified in `app-ui.md` and shown in `prototypes/v3.html`.

## 10. Decisions log

**2026-11-26, round 1**
1. Hotkey only, never a wake word.
2. `voice-control-config.json` owns commands and workspaces; humans and agents edit it.
3. Two hold keys, standard and non-conflicting, rebindable.
4. Speed is measured; the harness ships in v1.
5. Model loads on demand, unloads on idle (`settings.json`); a hotkey can pre-warm.
6. Mic follows the platform standard: open on key-down only.
7. GPUI, for response time.

**2026-11-26, round 2**
1. App is macOS only. Linux runs CI for the Rust core; macOS CI only for macOS code.
2. Commands are fixed and snappy: no accessibility-tree traversal.
3. Action vocabulary as in §5.2.
4. Agents go through the CLI (`jisuno control`); the file stays hand-editable.
5. Confirmation for dangerous commands; required for `shell.run`.
6. Phrases take `{slot}` parameters in v1.
7. macOS keys as in §8.
8. Warming has its own key, separate from the hold keys.
9. Idle unload default 10 min; measurement and CI plan as in §3 and §6.1.

**2026-11-26, round 3**
1. Hold-key conflicts are handled by rebinding in `keybindings.json`; no extra guard needed
   beyond the hold-alone rule in §8.
2. Platform code for the menu bar item and HUD window in `jisuno-platform` is accepted.
3. Config lives in `~/.config/jisuno/`.
4. Working folder is `~/github/jisuno`.
5. The `voicetools` crate is left as is (no final release, no yank).
6. Reference machine: the owner's MacBook Air M1, 8 GB (§6.1).
7. `kolisachint/jisuno` starts with fresh git history; `voicetools` keeps its own.

**2026-11-26, round 4** (proposals the owner handed to the orchestrator)
1. `jisuno serve` and the hoocode line protocol stay; serve uses the app's pipeline.
2. The whisper backend is dropped. Parakeet only.
3. Model: Parakeet TDT 0.6B **v3** int8 is the default (multilingual). v2 int8 (English) is an
   optional download in Settings → Model and `jisuno models`. One model is loaded at a time.
4. First run writes all four config files in full, every key with its default, each with a
   `"$schema"` key pointing to a local schema in `~/.config/jisuno/schemas/` (written at the
   same time, no network) so editors complete and check them. `keybindings.json` becomes an
   object, `{"$schema", "bindings": [...]}`, so it can carry the key.
5. Insert: paste (with clipboard save/restore) is the default. Type (synthetic key events) is
   the fallback: used for apps listed in `settings.json` `insert_type_apps`, and automatically
   when the clipboard write fails.
6. Text goes to the app that was focused at key-down. If that app quit or its window closed by
   key-up, nothing is inserted anywhere else: the text stays in Recent and the HUD says so
   ("Focus lost: text in Recent").
7. Secure input (a password field or app holding Secure Event Input) blocks the event tap.
   While it is on, the menu bar icon shows a lock badge and the popover names the app. The HUD
   shows "Secure input on (<app>) · keys paused" once per holding app per session (round 6, item 5).
8. First hold key wins (§8).
9. A dictation is capped at 2 min (`dictation_limit_s`, default 120; hands-free too). The HUD
   shows a countdown for the last 15 s (from 1:45 with the default); at the cap Jisuno stops and transcribes, as if released.
10. Settings → Audio has a mic picker (default: system input). If the input is Bluetooth, a
    warning explains the quality and latency cost; it also appears once in the HUD. A missing
    device falls back to the system input with a HUD note.
11. A failed step stops the command; the HUD shows which step failed and why (§5.1).
12. Slots use fixed lists where the values are known (`{window}`, `{place}`, `{workspace}`,
    `{theme}`, `{app}` from installed apps). Free text (`{name}` and declared free slots) is
    allowed once per phrase, at the end. Details in `voice-control.md`.
13. Commands take an optional per-app `when` (§5.1).
14. No spoken punctuation and no voice editing ("delete that") in v1; the model's own
    punctuation and casing are used as is.
15. Privacy: the last 5 transcripts are kept in memory only (Recent), gone on quit. No
    telemetry. The only network use is the model download.
16. Distribution: signed and notarized `.app`, as a GitHub release (zip) and a Homebrew cask.
    The CLI is on crates.io as `jisuno` (`cargo install jisuno` builds the CLI only; the app
    is built with the `app` feature for packaging). Updates are manual in v1 (`brew upgrade`
    or a new download); no update check, which keeps rule 15. Revisit Sparkle after v1.

**2026-11-26, round 5**
1. Jisuno and `voicetools` are separate products with no runtime relation. Jisuno downloads
   and stores its own models (`~/Library/Application Support/jisuno/models`), mirrors them on
   its own `kolisachint/jisuno` release (`models-v1`), and never reads voicetools paths, env
   vars, or release assets.

**2026-11-26, round 6** (owner sign-off of `app-ui.md` and `prototypes/v3.html`)
1. `app-ui.md` and `prototypes/v3.html` are signed off. All docs in `docs/design/` are signed off;
   the UI build may start.
2. Fonts: macOS system fonts, nothing bundled. SF Pro for UI text, SF Mono for code and key caps.
   Inter and JetBrains Mono are dropped (`app-ui.md` §1.2).
3. Performance targets on the reference Mac: cold load ≤ 1.5 s; memory warm < 1 GB; memory
   unloaded < 60 MB (§6.1).
4. Popover: the workspace starter stays dropped.
5. Secure input copy is `Secure input on (<app>) · keys paused` everywhere. This fixes round 4
   item 7.
6. Login item key is `login_item`, as in `settings.schema.json`. `launch_at_login` is dropped.
7. The partials toggle lives only in `settings.json` `partials`, in Settings → General.
   `hud.show_partials` is removed from `theme.json`. `hud.show_latency` stays in `theme.json`.
8. Esc in `confirming` is already in `keybindings.md` §3 (8 default bindings); removed from the
   `app-ui.md` conflicts list.
9. The rest of the `app-ui.md` decisions list is accepted as written. Conflicts in `app-ui.md` §11
   are resolved there, one line each.
10. `theme.json` has a schema (`crates/jisuno-logic/schemas/theme.schema.json`) and defaults
    (`crates/jisuno-logic/defaults/theme.json`). Every key is optional; a missing key uses its
    default.
11. `docs/user/src/config-files.md` lists the `theme.json` keys.

**2026-11-26, round 9**
1. The model runs in a helper process (`jisuno asr-worker`) started on load and stopped on
   unload, so unloading returns all model memory to the system. App memory with the model
   unloaded is measured at 32-39 MB.
2. Warm memory target is raised from < 1 GB to < 1.2 GB for v1. The Parakeet v3 int8 encoder
   alone needs ~1.06 GB in ONNX Runtime; every runtime setting was measured
   (`crates/jisuno-asr/PERF.md`, "Memory"). Idle unload (default 10 min) frees all of it.
3. Streaming: audio is split at pauses during the hold and each segment is decoded in the
   helper as its own utterance; key-up decodes only the tail. Measured key-up to text 21-22 ms
   with natural pauses; a long burst with no pause decodes in full (~160 ms for 5.8 s).
4. Debug hooks (`--debug-wav`, `--debug-hold-ms`, `--debug-open`, fake helper) exist only with
   the `dev` cargo feature; release builds never include them.
5. Logs never contain dictated, partial, or command text unless `JISUNO_LOG_TEXT=1`.

**2026-11-26, round 10**
1. `ax.*` uses direct attributes first, then a bounded search of the focused window (depth <= 4,
   <= 300 elements); never unbounded. Supersedes "never a scan" in §5.2 and round 2 item 2.
   Details: `voice-control.md` changelog round 8 (also: `center` = 60% of the visible frame;
   `shell.run` timeout 60 s with reason `shell timed out after 60 s`).
2. `language` is removed from `settings.json`: Parakeet v3 detects the language per utterance and
   v2 is English only, so there is nothing to choose.
3. `login_item` registers Jisuno as a login item through `SMAppService.mainApp` (macOS 13+).
4. Settings -> Performance runs the bundled `jisuno-bench` (shipped inside `Jisuno.app` next to
   `jisuno`); there is no `jisuno bench` subcommand.

**2026-12-04, round 7** (owner decisions from the Linux, HUD and Nemotron work; `app-ui.md` §13 lists them in full)
1. Linux is a product target: Jisuno runs on Hyprland on Wayland (Omarchy), on x86_64 and aarch64. Other
   compositors are out of scope. The core stays pure and tested on every platform. This supersedes "macOS only"
   in round 6 and in §1 above.
2. Linux hotkeys come from Hyprland binds that run `jisuno ctl <action>` over the app's control socket. The app
   reads no global keys on Linux. `jisuno setup hyprland` writes the binds; the user adds the `source` line.
3. Pause and resume: ⌃⌥P (`voice.pause`, listening context) on both platforms, in hands-free sessions. Paused audio
   is not sent to the model and the dictation limit stops.
4. A second ASR family: Nemotron Speech Streaming 0.6B int8, cache-aware, with 80, 160, 560 and 1120 ms chunks.
   The default is 560 ms (provisional). Parakeet v3 stays the default model (superseded 2026-12-12: Nemotron is the app default). The weights are under the NVIDIA Open
   Model License, which requires its licence text with redistributed copies (`MODELS_NOTICE.md`).
5. The HUD is a pill with a confidence badge gated by `hud_confidence` (default on). Palettes are `jisuno-dark`
   (default) and `jisuno-light`, with the token values in `app-ui.md` §1.1.
6. The pause-split default is 0.5 s. The 0.2 s value split phrases mid-word.
7. Model export and the release: `scripts/nemotron/export.py` produces the files. A manual workflow checks the int8
   output against `scripts/nemotron/expected-int8.sha256` before it publishes the `models-nemotron-v1` release.
   Users can run the export and install it with `jisuno models import`.

**2026-12-06** (issue #10; supersedes round 1 item 14 for dictation cleanup)
1. Dictation text cleanup is an opt-in setting, `dictation_cleanup` in `settings.json`, default off
   (`crates/jisuno-logic/src/text_cleanup.rs`). When on, the final transcript gets spoken punctuation
   ("comma", "colon", "semicolon", "full stop", "question mark", "exclamation mark"), "new line" and
   "new paragraph" as line breaks, and removal of the filler words "um", "uh", "uhm" and "erm" before
   insert and Recent. Off keeps the model's text as it is. Voice editing ("delete that") stays out of v1.
   No Settings UI control yet; the key is in `settings.json`.

**2026-12-12** (owner request: UI fixes, model reliability, streaming default; supersedes round 7 item 4 on the default model)
1. The app's default model is Nemotron Speech Streaming 0.6B int8 at 560 ms. Parakeet v3 is the fallback: when the
   selected model is not downloaded or fails to load and v3 is installed, the app loads v3 for that run and shows a
   HUD note; the selection in `settings.json` does not change. Downloading the selection or choosing another model
   ends the fallback. Existing `settings.json` files keep the model they name. The CLI commands (`setup`,
   `transcribe`, `serve`) keep Parakeet v3 as their default.
2. Unloading during a load cancels the load. A failed load reads as cold and is retried on the next hold. A helper
   call that times out while the helper is still running (a partial past 30 s, a decode past its budget) drops the
   helper like a crash, so the next hold starts a fresh one instead of waiting behind it.
3. The HUD uses one window per session, updated in place; states no longer close and reopen windows, which showed
   two pills during the fade. Live text keeps the last 40,000 characters (was 90) in a wrapped, vertically scrolling
   area up to 600 pt wide and 180 pt tall, which follows new text unless the user scrolls up. On macOS the window
   passes clicks through except over the pill, so the transcript can be scrolled.
4. The Settings window is resizable (minimum 640 x 420) and zooms from 70% to 200% in 10% steps: Cmd + / Cmd - /
   Cmd 0 (Ctrl on Linux), or the Zoom control under the sidebar. The zoom lasts for the app session.
5. The menu bar popover is a pop-up panel above other windows on every Space, and a click on the status item right
   after the popover closed on focus loss no longer reopens it. The status item sets an autosave name and stays
   visible. Opening the popover activates the app, so it takes focus and shows in front of the active app instead
   of behind it.
6. Input Monitoring reads as allowed while the key tap runs, whatever `IOHIDCheckAccess` reports (that check can
   stay stale after a grant, mostly for re-signed builds). The tap is retried every 2 s while it is down, without
   waiting for the check, and a tap that starts after launch clears the launch error.
7. New `hud` value `caret`, now the default: the HUD opens next to the focused app's text caret (Accessibility
   `AXSelectedTextRange` + `AXBoundsForRange`, 80 ms messaging timeout), below the caret's line or above it when
   there is no room below, never over it, kept on the caret's display. Apps that report no caret get the notch
   position. The window stays put for the session; a new session moves a reused window to the new caret. On macOS
   the live text column is half the display width, 420 to 960 pt (was a fixed 600). Existing `settings.json` files
   keep the `hud` they name.
8. Live text is polled every 100 ms for a cache-aware model (Nemotron), 400 ms for Parakeet, so a decoded chunk
   reaches the HUD within about 100 ms instead of up to 400 ms.
9. New `settings.json` key `dictionary` (object, default empty): whole-word, case-insensitive replacements applied
   to final dictated text after `dictation_cleanup`, longest key first, not to live text. Settings shows the count
   and an Edit button that opens `settings.json`, adding an empty `dictionary` when the file has none. It does not
   bias the model; vocabulary biasing is left open.
10. The macOS HUD panel is borderless with no window shadow. gpui opens it titled, so AppKit drew a frame and a
    shadow around the whole transparent window, which showed as a see-through box behind the pill. On Linux the HUD
    layer surface sets its input region to the pill, so its transparent margins pass clicks to the windows below.

## 11. Open questions

None. All design docs are signed off (round 6). Next: the implementation plan and the UI build.
