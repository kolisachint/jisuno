# Jisuno: design

Status: current. Decisions are logged in §10; a later round wins over an earlier one and over older text.
Companion documents: `app-ui.md`, `keybindings.md`. Prototype: `prototype/jisuno-v6.html`.

## 1. What Jisuno is

**Jisuno is a dictation tool. It is not a command center.** It is a menu bar app on macOS and an app for
Hyprland on Wayland (Omarchy) on Linux.

- **One way to use it:** hold Right Option (Right Alt), speak, let go. The text goes in at the cursor. Esc cancels.
- **Local:** speech stays on the computer. The model loads on demand and leaves memory when idle.
- **Fast:** at most 150 ms from key-up to text with a model in memory (§6).
- **Quiet:** an overlay shows the words while you speak, then goes. Nothing is asked at launch.
- **Files are the settings:** `settings.json`, `keybindings.json`, `theme.json`. The Settings window is a view of
  them.

Not part of Jisuno: voice commands, a command key, hands-free mode, pause, a wake word, voice editing. Other Linux
compositors are out of scope.

It is separate from `voicetools`: no shared code, config, models or release files.

## 2. Repo layout

See the repo map in [`AGENTS.md`](../../AGENTS.md) and [`docs/dev/src/architecture.md`](../dev/src/architecture.md).
Rule: anything that can be pure goes in `jisuno-logic` or in a view model, so it is tested on Linux.

## 3. CI

See [`ci/README.md`](../../ci/README.md). Speed numbers from shared runners are recorded, never gated.

## 4. Config files

`~/.config/jisuno/`, with the keys in [`docs/user/src/config-files.md`](../user/src/config-files.md). They reload
when saved. A file with a mistake is not used, and the values from before stay.

## 5. Dictation

The microphone opens at key-down, so no speech is lost. Words show while you speak. At key-up the last words are
decoded, the text goes into the app that had focus at key-down, and it is kept in Recent (memory only). If that app
is gone, or takes no text, it waits in Recent.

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

- `model_load: on_demand` (default): nothing is in memory at login.
- A hold while unloaded starts the load under your speech. Only the part of the load that is left at key-up adds
  delay. The warm key (⌃⌥W) loads it ahead of time.
- `unload_after_idle_min` (default 10, 0 = never) unloads after no use.

## 8. Keys

See `keybindings.md`.

## 9. Permissions

macOS: Microphone and Accessibility. Linux: none. The flow is in `app-ui.md` §6.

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

**2026-12-23, round 11: dictation only** (owner decisions on prototype v5.1 and v6; supersedes every earlier item on
commands, hands-free, pause, agents and the first run)
1. Jisuno is a dictation tool, not a command center. Voice commands, the command key, `jisuno control`,
   `voice-control-config.json`, hands-free mode and pause are removed, with their code. The dictation itself stays as
   it is.
2. One key: hold Right Option (Right Alt). Esc cancels.
3. Nothing is asked at launch. Setup goes one step at a time, and a question comes only from its button. What works
   is not asked for again.
4. macOS needs Microphone and Accessibility. Input Monitoring is dropped: the key tap is a default tap.
5. On Omarchy, one button connects the dictation key through Omarchy's own dictation switch, and Undo gives it
   back. Jisuno ships its own bar item, made with Omarchy's bar parts.
6. The bar menu is the same on macOS and Omarchy, and Quit is its last row.
7. Words have three levels: white, yellow (slightly unsure), red with an underline (very unsure). The score badge has
   no colour. The limits 0.70 and 0.50 are a first guess, to be tuned with real recordings.
8. One mark (the wave) and one line icon set on both systems. The app icon is the violet wave.
9. Settings has seven panes: Commands is gone, Permissions is new, Performance and Files are now Advanced.
10. Files from older versions keep working: removed keys and commands in them are skipped.
11. Setup offers the model that `settings.json` names (Nemotron), not always Parakeet.
