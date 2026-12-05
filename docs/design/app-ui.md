# Jisuno: app UI (visual and behavior spec)

Status: signed off 2026-11-26 (round 6, `jisuno.md` §10). Prototype `prototypes/v3.html` signed off with it.
Last update: 2026-12-04 (round 7, §13): colours (§1.1), HUD pill (§3), Settings (§5) and Linux follow the code
in `crates/jisuno-ui/src/tokens.rs`, which wins over the round 6 values where they differ. Prototype: `prototypes/v3.html`
(round 6 picture, not updated for round 7).
Sources: `jisuno.md`, `keybindings.md`, `voice-control.md` (signed off 2026-11-26). Where this doc
and a signed-off doc differ, the signed-off doc wins; the differences were listed in §11 and are resolved there.

## 0. Principles

1. One cue, not chrome: the HUD shows what the user needs now, then gets out of the way.
2. Exact copy: every string below is the string the app shows. Code does not paraphrase.
3. Mode is never colour alone: each mode has a text label (`Dictate`, `Command`) and its own glyph state.
4. Quiet first: inkuno's Quiet look; Jisuno adds two accents and nothing else.
5. Native behaviour: system Settings deep links, Reduce Motion and VoiceOver respected.

## 1. Tokens

### 1.1 Colour: Quiet palettes and Jisuno accents

Source: `crates/jisuno-ui/src/tokens.rs` (`QUIET_LIGHT`, `QUIET_DARK`, `DICTATE_*`, `COMMAND_*`, `HUD_TOKENS`).
The values below are copied from there, and that file's tests check them. The palettes are named `jisuno-light`
and `jisuno-dark` (`theme.json` `name`). The round 6 values came from inkuno's Quiet theme; round 7 replaces them.

| Token | jisuno-light | jisuno-dark | Use |
|--|--|--|--|
| `bg` | `#ffffff` | `#15131f` | window sheet, Settings main |
| `panel` | `#fbfaff` | `#1d1a2b` | cards, raised fields |
| `ground` | `#f3f1f9` | `#0f0d18` | Settings sidebar, window background |
| `code_bg` | `#f8f7fc` | `#1a1726` | JSON preview |
| `popover` | `#fdfcff` | `#1b1828` | popover and menus |
| `border` | `#e6e2f0` | `#2d2940` | hairlines, card borders, 1 px |
| `text` | `#1c1a26` | `#ece9f5` | body text |
| `soft` | `#625d73` | `#9b96ad` | secondary text, hints |
| `selected` | `#ece6fd` | `#2e2550` | selected row |
| `chip` | `#f4f2fa` | `#241f35` | key caps, inline chips, control tracks |
| `chip_line` | `#e0dcec` | `#3a3452` | chip and control outlines |
| `caution` | `#c4314b` | `#ff7b8a` | errors, destructive |
| `ok` | `#1f7a4a` | `#4ade80` | success |
| `warning` | `#9a5b00` | `#fbbf24` | warning badge, notices |
| `pill` | text at 7.2 % | text at 7.2 % | selected sidebar item (`PILL_ALPHA`) |

Contrast (WCAG, computed from the values above). Light / dark, on `bg`: `text` 17.1 / 15.3; `soft` 6.3 / 6.4;
`ok` 5.3 / 10.5; `caution` 5.4 / 7.4; `warning` 5.4 / 11.0. On `selected`: `text` 14.1 / 11.7, `soft` 5.2 / 4.9.
Status colours on `selected` in light are 4.4 to 4.5, so a status line on a selected row uses `text`.

Jisuno's two accents (the same fills in both palettes):

| Token | jisuno-light | jisuno-dark | Use | Contrast on `bg` (light / dark) |
|--|--|--|--|--|
| `dictate` (fill) | `#8b5cf6` | `#8b5cf6` | bars, orb, dots, selection outline, toggle on | 4.2 / 4.3 (non-text, 3:1 rule) |
| `dictate_text` | `#6d28d9` | `#c4b5fd` | dictate text and glyph, primary button fill | 7.1 / 9.9; 5.9 / 7.6 on `selected` |
| `command` (fill) | `#06b6d4` | `#06b6d4` | command bars and badges | 2.4 / 7.6. Never used alone as text or glyph on light |
| `command_text` | `#0e7490` | `#67e8f9` | command text and glyph | 5.4 / 12.7; 4.4 / 9.7 on `selected` |

Primary button: fill `dictate_text`, label `#ffffff` (light, 7.1:1) or `#15131f` (dark, 9.9:1).

Theme resolution (`Theme::from_theme_json`): `appearance` `system` follows macOS (`fixed` uses `name`). A custom
`accent_dictate` or `accent_command` keeps its fill, and its text variant is derived with `legible` (4.5:1).
The `theme.json` defaults `#8b5cf6` and `#06b6d4` count as unset, so the violet and cyan fills above apply.

HUD, always dark whatever the palette (`HUD_TOKENS`). Contrast on the HUD fill `#141122`:

| Token | Value | Contrast | Use |
|--|--|--|--|
| `bg` | `#141122` at 94 % | | pill fill |
| rim | white at 9 % | | 1 px outline |
| `text` | `#f5f3ff` | 16.9 | confirmed live text, label |
| `soft` | `#9e98b5` | 6.7 | meta, `listening…` |
| `chip` | `#26213a` | | chips, control fill |
| `dictate` / `dictate_deep` | `#a78bfa` / `#7c3aed` | 6.8 | dictate orb gradient, waveform |
| `command` / `command_deep` | `#22d3ee` / `#0891b2` | 10.3 | command orb gradient, waveform |
| `paused` | `#fbbf24` | 11.1 | paused ring, medium confidence |
| `processing` | `#60a5fa` | 7.3 | processing ring |
| `ok` | `#4ade80` | 10.6 | done, high confidence |
| `err` | `#f87171` | 6.7 | errors, low confidence, stop button |
| glow | state colour at 35 % | | outer glow (blur 22) |

### 1.2 Type

macOS system fonts, nothing bundled (round 6). SF Pro for UI text (`-apple-system`, `SF Pro Text`),
SF Mono for code, paths and key caps (`ui-monospace`, `SF Mono`). No font files ship with the app. On Linux the UI uses Inter and the mono role uses JetBrains Mono
(`tokens::ui_font()` and `mono_font()`; round 7).

| Role | Size / line | Weight | Used for |
|--|--|--|--|
| `display` | 20 / 26 | semibold | Welcome title |
| `title` | 15 / 22 | semibold | pane titles, popover app name |
| `body` | 13 / 18 | regular | rows, popover items, HUD text |
| `label` | 13 / 18 | medium | row labels, buttons |
| `caption` | 12 / 16 | regular, `soft` | hints, status lines, HUD notes |
| `micro` | 11 / 14 | medium, caps, +0.05 em | section labels, HUD mode label |
| `mono` | 12 / 18 | regular | JSON, paths, the countdown |
| `kbd` | 11 / 14 | mono | key caps |

The HUD mode label is set in caps by style; the string is `Dictate` or `Command`.

### 1.3 Spacing, size, radii, elevation

- Grid: 4 px. Steps: 2, 4, 6, 8, 12, 16, 20, 24.
- Controls at least 26 px high; popover rows 26 px; settings rows 8 px vertical padding.
- Radii: `kbd` 4, control 6 (fields, buttons, rows), card 12 (`CARD_RADIUS`), window and popover 12,
  HUD pill radius = half its height (52 pt row, 44 pt chip), live-text area 22.
- HUD pill geometry (`tokens.rs`): row 52 pt, chip 44 pt, padding 8 pt left and 14 pt right, orb 36 pt (28 pt
  on chips), min width 240 pt, max 560 pt. Window 600 × 200 pt (the pill, glow and two lines of live text).
- Shadows: HUD drop shadow (0, 8, 24) at black 45 %, plus the state glow (blur 22). Popover
  `0 1px 3px rgba(0,0,0,.05)` and `0 8px 24px rgba(0,0,0,.10)` in both palettes.

### 1.4 Motion

| Token | Duration | Use |
|--|--|--|
| `fast` | 90 ms | level bars (redraw) |
| `base` | 180 ms | HUD show and hide, popover open |
| `slow` | 350 ms | window move when the app places a window |
| `pulse` | 800 ms | menu bar icon while loading, opacity 1 to 0.35 |
| `spin` | 600 ms | HUD decoding spinner |

Easing: ease-out in, ease-in out. The HUD fades in and moves 6 px down (notch and cursor).

## 2. Menu bar icon

Glyph: five bars, 18 × 14 pt, stroke 1.8, round caps (as `prototypes/v3.html`). Idle is drawn in the
menu bar's ink colour. The listening colours need a non-template image (§12).

| State | When | Glyph | VoiceOver label |
|--|--|--|--|
| `idle` | nothing running | bars in the menu bar colour; at 40 % opacity when the model is not in memory | `Jisuno, idle` |
| `listening-dictate` | a dictation or hands-free session is recording | bars in `dictate_text` | `Jisuno, dictating` |
| `listening-command` | a command hold is recording | bars in `command_text` | `Jisuno, command` |
| `loading` | model load running | `idle` glyph, pulsing (`pulse`) | `Jisuno, loading model` |
| `error` | an error from §8 is active | `idle` glyph with the warning badge | `Jisuno, needs attention` |

Badges (9 × 9 pt, bottom right of the glyph; lock sits left of the warning when both show):

| Badge | Shown while | Fill | Label suffix |
|--|--|--|--|
| lock | Secure Input is on | `text` | `, secure input on` |
| warning | an §8 error is active (invalid config, permission off, no mic, model missing) | `warning` | `, needs attention` |

Click opens the popover (§4). The icon label changes with state; the badge also reads in the popover.

## 3. HUD

### 3.1 Position

Key: `settings.json` `hud` (Settings → General → Overlay → Position: Notch, Cursor, Off).

| Value | Placement | Notes |
|--|--|--|
| `notch` (default) | the pill hangs 8 pt below the bottom edge of the notch, centred; on a Mac without a notch, 8 pt below the menu bar, centred | top offset from the screen's safe-area inset, not a constant; the pill does not fuse with the bar |
| `cursor` | 24 pt below the mouse pointer, centred | pointer, not text caret (§13) |
| `off` | not drawn | tones and the icon still work; failures show in the popover and the icon badge (§12) |
| Linux | layer-shell overlay, namespace `jisuno-hud`, anchored top centre; `cursor` anchors top-left with margins from `hyprctl cursorpos` | transparent background; hands-free controls take clicks through the input region |

### 3.2 Timing

| Rule | Value |
|--|--|
| HUD appears after a hold has lasted | 150 ms (`keybindings.md` §4) |
| Release before 150 ms (a tap) | no HUD, no tone, no transcription; a model load started by this press is cancelled |
| Show and hide | `base` (180 ms) |
| Level bars redraw | `fast` (90 ms) |
| Partial text update | as the decoder returns it, only when warm |
| Countdown | from elapsed 1:45 (`COUNT_AT`) |
| One HUD state at a time | a new state replaces the old one. A hold in progress is never replaced: a config error that arrives during a hold is not drawn in the HUD; the icon badge and the Files pane show it until the file is fixed. |
| Tones (`sounds: true`) | start dictate 880 Hz, start command 660 Hz, stop dictate 1320 Hz, stop command 990 Hz, cancel 300 Hz; 60 ms each |

### 3.3 States

The pill has one row (orb, waveform, label, meta, badge, controls) and an optional live-text area below it.
Labels keep the round 6 copy. The mode word is the label; `esc to cancel` and the countdown are meta, which
is `micro` or `mono`. Anatomy (round 7, spec A):

- **Orb**: 36 pt circle. Listening dictate: `dictate_deep` to `dictate` gradient with a white mic glyph.
  Command: `command_deep` to `command` with a `⌘` glyph. Paused: 2 px `paused` ring with two pause bars on
  `chip`. Processing: 2 px `processing` ring with a brighter 90° arc (static; no self-animation). Done,
  inserted, ran: filled `ok` circle with a check. Error, cancelled: `err` ring with `!` or `×`.
- **Waveform**: 13 bars, 3 pt wide, 3 pt gap, height from the level history (min 4 pt, max 26 pt, rounded). Outer
  bars fade from 45 % alpha to full at the centre. Processing and done show a flat dotted line at 40 %.
- **Label**: `body` semibold in `text`. **Meta**: `micro` in `soft`, right of the label.
- **Badge**: when the model reports a confidence (and `hud_confidence` is on): 22 pt high pill, radius 11,
  `mono` semibold, for example `98%`. Fill is the band colour at 18 %, text the band colour. High (≥ 0.90)
  `ok`; medium (≥ 0.70) `paused` amber; low `err`. Hidden when unknown.
- **Controls**: only in hands-free sessions. Pause or resume (28 pt circle, `chip`, pause or play glyph) and stop
  (28 pt circle, `chip`, 10 pt rounded square in `err`). Hold sessions show no buttons; the key is the control.
- **Load bar**: 3 pt along the bottom, inset 18 pt, state colour (H3).

Confidence bands (`CONFIDENCE_HIGH` 0.90, `CONFIDENCE_MEDIUM` 0.70). Badge text: round half up, clamped 0 to 100.

| # | State | Trigger | Exact copy | Dismiss |
|--|--|--|--|--|
| H1 | Listening, dictate | hold Right ⌥ past 150 ms; or ⌃⌥Space | label `Dictate`, meta `esc to cancel`; hands-free: meta `hands-free · esc to cancel`; controls in hands-free | key-up (or toggle again); Esc cancels |
| H2 | Listening, command | hold Right ⌘ past 150 ms | label `Command`, meta `esc to cancel` | key-up; Esc cancels |
| H3 | Model loads under speech | hold while the model is not warm | 3 pt load bar, meta `loading model while you speak` | removed when warm |
| H4 | Live partial text | warm model and `partials: true` | live area (below): confirmed words in `text`; the provisional tail (the last word, or `stable_len` characters when the model gives it) in italic `soft`; words below medium confidence in `err` at 85 % with a 2 px `err` underline (not under the leading space); caret `▍` in the state colour. Before the first word: `listening…` in `soft` | with the utterance |
| H5 | Countdown | elapsed 1:45 of a dictation or hands-free session | meta `0:15 left` (mono), counting to `0:00`. Paused time does not count | at 2:00 the HUD stops and transcribes as if released |
| H6 | Decoding | key-up, or hands-free end | label mode, static spinner, meta `decoding`; `finishing model load` while still loading | the result |
| H7 | Inserted | dictation inserted | chip (44 pt): `Inserted 9 words`; confidence badge when known; `<n> ms` after it only if `hud.show_latency` | 1.2 s |
| H8 | Ran command | command steps all succeeded | chip: `Ran "start working"` | 1.3 s |
| H9 | Cancelled | Esc while listening or confirming, or while paused | chip: `Cancelled`; nothing inserted, nothing run | 0.7 s |
| H10 | Confirm prompt | a command with `confirm: true` | `Run "clean build"? cargo clean · Return to run · Esc to cancel` | Return runs (H8); Esc cancels (H9); 6 s with no answer shows `Not run` for 1.0 s |
| H11 | No match | matcher finds nothing close enough | `Did you mean "start working"?` (plain text); nothing runs | 2.5 s |
| H12 | Step failure | a step fails; earlier steps stay done | chip `Step 2 of 3 failed: window.tile · no window "terminal"` | 4 s; Recent row tagged `failed` |
| H13 | Config error | a file fails validation on reload | chip `keybindings.json:12: unknown key "hald" · using last good config` | shown once, 6 s; icon warning badge stays until a valid reload |
| H14 | Focus lost | the app that had focus at key-down quit, or its window closed before key-up | chip `Focus lost: text in Recent` | 4 s; Recent row tagged `not inserted` |
| H15 | Secure input (macOS) | a hold or key while Secure Input is on | chip `Secure input on (<app>) · keys paused` | 3 s; once per app per session; lock badge stays while on. Linux never reports it |
| H16 | Bluetooth mic (macOS) | first utterance on a Bluetooth input in a session | note `Bluetooth mic: lower quality, more latency` under the listening row | once per session |
| H17 | Missing device | `input_device` names a device not connected | note `Mic "<name>" not found · using system input` | each utterance until fixed |
| H18 | Model ready | load finished with no hold running | chip `Model ready` | 0.9 s |
| H19 | Paused (round 7) | ⌃⌥P, or the pause button, in a hands-free session | label `Paused`, meta `⌃⌥P to resume · esc to cancel`; amber ring with pause glyph; play glyph on the button. Audio is not sent to the model and the dictation limit stops | ⌃⌥P resumes (H1); Esc cancels (H9); ⌃⌥Space ends and transcribes (H6). Pause during a hold is ignored |

Copy marked *new* in §7, and H16 and H17, approved in round 6. H19 and the Linux copy in §13 are round 7.

## 4. Popover

Opens from the icon. Width 310 pt, padding 6, popover shadow, `popover` fill, `micro` section labels.

| Row | Shows | Action |
|--|--|--|
| Header | `Jisuno`; the model name `parakeet-tdt-0.6b-v3-int8`; state dot | none |
| Model | `Warm · ~0.9 GB · unloads in 10 min`, or `Not loaded · loads on first use`, `Loading…`, `Not downloaded` | `Warm model` (shows `⌃⌥W`) / `Unload model` / `Download model` |
| Permissions | macOS: `Microphone`, `Accessibility`, `Input Monitoring`; Linux: `Microphone`, `Text insertion`, `Hotkeys`. Each `Allowed` (`ok`) or `Not allowed` (`warning`) | a row not allowed opens its System Settings pane (§6; on Linux the Welcome window carries the steps) |
| Secure input | only while on: `Secure input on (<app>) · keys paused` (`caution`) | none |
| Recent | last 5 results, memory only: text, tag `failed` / `not inserted` where set; `Nothing yet.` when empty | click copies the text (`Copied` toast) |
| footer | caption `Recent is kept in memory until you quit` | none |
| `Settings…` | `⌃⌥,` (macOS) / `Ctrl+Alt+,` (Linux) | opens Settings |
| `Quit Jisuno` | `⌘Q` | quits |

`unloads in N min` shows the `unload_after_idle_min` value; `0` shows `stays loaded`.
Recent shows commands too, as `⌘ start working`.

## 5. Settings window

Window 860 × 580 (min 760 × 500), round 7 (`tokens.rs` `SETTINGS_WINDOW_W` and `SETTINGS_WINDOW_H`). Sidebar 208 pt on
`ground`; main on `bg` with 28 pt padding. Each pane has a page header: a `display` or `title` title and a one-line
`caption` in `soft` that says what the pane is for, then its cards. Every control writes its file at once (atomic
write, hot reload, `keybindings.md` §9); an error shows the §8 message.

**Sidebar.** Header: a 28 pt violet orb (`dictate` to `dictate_deep`) with a white mic glyph, `Jisuno` in `title`
semibold, and a `caption` with the version and the model line. 16 pt gap. Then eight items: 32 pt high, radius 8,
10 pt horizontal padding, a 16 pt glyph in `soft`, then the label. Selected: `selected` fill, semibold label, and a
3 × 16 pt accent bar in `dictate` at the left edge. Hover: text at 5 %.

**Cards.** `panel` fill, 1 px `border`, radius 12. A `micro` uppercase `soft` label sits above each card. Rows are
separated by hairlines (`border`), at least 44 pt high, with 10 pt vertical and 14 pt horizontal padding. A row has
its label (`body`) and a description (`caption`, `soft`, in plain words) on the left, and its control on the right.
Raw keys such as `hud_confidence` are not shown in rows. They are shown on the Files pane and in tooltips.

**Controls** (`components.rs`): toggle 36 × 20 (on: `dictate` track and white knob; off: `chip_line` track);
segmented control (`chip` track, radius 8; selected segment is `panel` with a 1 px border and `dictate_text` label);
stepper (− value +); select button (value ▾); buttons: primary (`dictate_text` fill, button label), secondary
(`chip` fill, `chip_line` border), destructive (`caution` text on `chip`); badge (20 pt pill, tint at 16 % with
coloured text); status dot and text; key cap (`chip`, `chip_line` border, radius 4, `kbd` mono).

| Pane | File | Cards and controls | Notes |
|--|--|--|--|
| General | `settings.json` | **Overlay**: Position (`hud`: Notch, Cursor, Off), Live text (`partials`), Show confidence (`hud_confidence`, on). **Insertion**: Insert text by (`insert`: Paste, Type), Apps that take typing (`insert_type_apps`, bundle ids), Restore clipboard (`restore_clipboard`). **Session**: Dictation limit (`dictation_limit_s`, 120), Hands-free silence (`hands_free_silence_ms`, 500), Sounds (`sounds`), Launch at login (`login_item`) | hold keys ignore the silence value |
| Audio | `settings.json` | Input device (`input_device`: System input by default, then the connected devices); Test the microphone (level meter, nothing recorded) | Bluetooth input shows the warning below; a missing device shows the note under H17 |
| Model | `settings.json` | **Model**: one card per model (radio, `model`). **Load** (`model_load`: On demand, At login); **Unload after idle** (`unload_after_idle_min`, 10, 0 = never); **Memory** status line with Warm now and Unload now. **Streaming latency** (streaming models only, see below) | one model is in memory at a time; switching unloads the current one |
| Keybindings | `keybindings.json` | the nine commands of `keybindings.md` §10: key, when, hold, `Set to default` | §5.1. Read only on Linux (§13) |
| Commands | `voice-control-config.json` | built-in commands; commands added by agents (`"agent": true`) under their own heading; workspaces | read-only: edit the file or use `jisuno control` |
| Appearance | `theme.json` | **Palette** (`name`: `jisuno-dark` default, `jisuno-light`); **Appearance** (`appearance`: `system`, `fixed`); **Accents**: Dictate (`accent_dictate`), Command (`accent_command`), both `#rrggbb`; **HUD**: style (`hud.style`, `island`, the only value in v1), Show latency (`hud.show_latency`) | key table in `docs/user/src/config-files.md`; `appearance` as §12 |
| Performance | none (reads `~/Library/Caches/jisuno/bench/*.json`) | table in §5.2 | `Run benchmark` runs the bundled `jisuno-bench --json` |
| Files | all four | one row per file: name, path under `~/.config/jisuno/`, `OK` or `Error`, `Open file`, `Copy error` (enabled on error); `schemas/` folder row | the error copy is the §8 message |

**Model cards.** Each card: name (`label` semibold), badges (`Default`, `Streaming`, `English` or `25 languages`,
size, licence), a one-line `caption`, a status badge (`Loaded` ok, `Downloaded` soft, `Not downloaded` warning)
and one action (`Download`, `Use` or `Remove`). A selected card has a 1.5 px `dictate` border and the `selected`
fill. The Nemotron card carries the NVIDIA Open Model License badge.

**Model download states** (round 8). While a download runs, the card shows `Downloading 42%` (`caption`) and its
action is `Cancel` (secondary), never `Download`. After Cancel the action reads `Cancelling…` and is disabled until
the download thread has exited, so a new download cannot meet its lock. `Download` is disabled on other cards while
another model downloads. A failed download shows `Download failed: <reason>` (`caution` notice) under its card until
the next start of that model; a user cancel shows nothing. Reasons: `No download source yet — use jisuno models import`
(HTTP 404), `the download server returned an error`, `could not reach the download server`,
`the downloaded file failed its check`, `another download of this model is running`, else `unexpected error`.

**Streaming latency** (round 7). Shown only when the selected model is cache-aware (Nemotron): a segmented control
80 ms | 160 ms | 560 ms | 1120 ms, with the caption "Lower latency shows words sooner; higher is more accurate."
The app does not apply the choice yet: the intent is logged as not wired, and the model uses its default (560 ms).
`jisuno transcribe --latency-ms` sets it on the command line. Word error rate per setting goes in the caption once
measured (`PERF.md`).

Warning text, Bluetooth (Audio pane, macOS), new copy: `Bluetooth input: audio is compressed and latency is higher. Use the built-in microphone for dictation.`

### 5.1 Keybindings (`keybindings.md` §9)

- Table: Command (file id, mono) · Key · When · Hold · action. All nine commands are listed; a command without a binding shows `Not set`.
- Click the key cell: it shows `Press keys…` (button in `dictate_text` outline).
- Press the chord (or hold one right-side modifier for a hold binding). The cell shows the display form live: `⌃⌥⇧⌘`, `Right ⌥`.
- Esc alone cancels the recording; the old binding stays.
- Conflict, inline under the row: `Taken by <command> (<when>)` with buttons `Replace` and `Cancel`. Replace rebinds and leaves the other command `Not set`.
- Errors, inline under the row (`caution`), from `keybindings.md` §7: the messages as written there.
- Warnings, inline under the row (`warning`), from `keybindings.md` §8: `Warning: "<key>" is a common app shortcut (<name>) · apps will stop getting it`. The binding is saved.
- Save is immediate. A failed write keeps the last good file and shows the message.
- `Set to default` restores the default for that command; a conflicting binding is handled as in Replace.

On Linux the table is read only, and **Write Hyprland config** writes the binds file (§13).

### 5.2 Performance (`jisuno.md` §6, §6.1)

| Metric | Target | Measured (reference Mac) |
|--|--|--|
| Key-up → text, warm, 5 s clip | ≤ 150 ms | not measured |
| Tail flush | ≤ 15 ms | not measured |
| Final decode, 5 s clip | ≤ 100 ms | not measured |
| Post-process | ≤ 2 ms | not measured |
| Insert (paste + clipboard restore) | ≤ 10 ms | not measured |
| Key-up → text, cold | no target set | not measured |
| Warm decode, 2 s and 15 s clips | no target set | not measured |
| Cold load | ≤ 1.5 s | not measured |
| Memory, warm | < 1.2 GB | not measured |
| Memory, unloaded | < 60 MB | not measured |
| Idle CPU | no target set | not measured |
| WER, LibriSpeech test-clean / owner set | no target set | not measured |

Footer caption: `Reference machine: MacBook Air M1, 8 GB, macOS 27.3. Numbers are recorded, not gated.`
Values come from the bundled `jisuno-bench`; the pane shows no simulated numbers.

## 6. Welcome window (first run)

First run is detected as: `~/.config/jisuno/settings.json` does not exist (§12). Window 540 × 580, title `Welcome to Jisuno`.

1. **Config files.** Written first, before anything else: `settings.json`, `keybindings.json`, `theme.json`, `voice-control-config.json`, each with every key at its default, and `schemas/` (`jisuno.md` §10.4). Shown as `Written to ~/.config/jisuno/`.
2. **Permissions.** Live: the window re-checks every second and on focus. Each row: name, reason, status, and the button.

| Permission | Reason (caption) | Pane (`x-apple.systempreferences:com.apple.preference.security?…`) |
|--|--|--|
| Microphone | `Records only while you hold a key.` | `Privacy_Microphone` |
| Accessibility | `Inserts text and moves windows.` | `Privacy_Accessibility` |
| Input Monitoring | `Lets the hold keys work in every app.` | `Privacy_ListenEvent` |

Status `Allowed` (`ok`) or `Not allowed` (`warning`); button `Open System Settings`. Pane links are unverified on macOS 27.3 (§12).
3. **Speech model.** `Parakeet TDT 0.6B v3, int8 · about 650 MB`, button `Download`, progress `Downloading 42% · 273 of 650 MB` with a bar (`dictate_text`), then `Downloaded` (`ok`). Caption: `Dictation works once the download finishes.`

Footer: `Start Jisuno` (primary) is enabled when all three permissions are `Allowed`. Otherwise the caption `Allow the three permissions to start.` shows. Starting does not wait for the model.

## 7. Error states

Icon: `badge` = the warning badge (§2); `lock` = the lock badge.

| Error | Where it shows | Exact copy | Icon | Recovery |
|--|--|--|--|--|
| No microphone | HUD on hold, 4 s (no mic opened); Audio pane | `No microphone found · dictation off` (new) | warning | connect a microphone; Audio pane refreshes |
| Microphone permission revoked | HUD on hold, 4 s; popover row; Welcome | `Microphone access is off · open System Settings` (new) | warning | `Open System Settings`, pane `Privacy_Microphone` |
| Accessibility revoked | HUD on insert, 4 s; text goes to Recent (tag `not inserted`); popover row | `Can't insert: Accessibility is off · text in Recent` (new) | warning | `Open System Settings`, pane `Privacy_Accessibility` |
| Input Monitoring revoked | no HUD (the keys do not reach Jisuno); popover row | row `Not allowed`; no HUD line | warning | `Open System Settings`, pane `Privacy_ListenEvent` |
| Model missing | HUD on hold, 4 s (no mic opened); popover `Not downloaded`; Model pane | `Model not downloaded · open Settings → Model` (new) | warning | `Download` in Settings → Model or popover |
| Model downloading | HUD on hold, persists while downloading (no mic opened) | `Model downloading · 42%` (new) | warning | wait |
| Invalid config | HUD once on reload, 6 s; Files pane `Error` and `Copy error` | `<file>:<line>: <message> · using last good config` (signed) | warning | fix the file; the last good config stays live; the badge clears on the next valid reload |
| Secure input on | HUD once per app per session, 3 s; popover row; lock badge | `Secure input on (<app>) · keys paused` (`keybindings.md` §8) | lock | leave the password field or the app holding it; keys resume |
| Focus lost | HUD, 4 s; Recent row | `Focus lost: text in Recent` (signed) | none | copy from Recent |
| Missing device | HUD note on each utterance (H17); Audio pane note | `Mic "<name>" not found · using system input` (new) | none | reconnect, or pick another device in Audio |
| Step failed | HUD, 4 s; Recent row `failed` | `Step 2 of 3 failed: window.tile · no window "terminal"` (signed) | none | fix the phrase or open the window; earlier steps stay done |

## 8. Accessibility

| Area | Rule |
|--|--|
| Icon | VoiceOver label per state (§2), updated on every state change. |
| HUD | role `status`, polite live region. The text of the state is the announcement. Level bars are decorative (hidden). The countdown is announced once, at `0:15 left`. |
| Keybinding recorder | `Press keys…` announced on start; the recorded chord announced on save; a conflict announced with its `Taken by` line. |
| Popover | every row is a button or a labelled item; the chord is read as words (`control option comma`). Esc closes. |
| Settings | every control reachable by Tab, labelled by its row label; Keybindings rows read as one line each. |
| Reduce Motion | the HUD fades without the slide; the loading pulse stops at 60 % opacity; the decoding spinner stops turning (the `decoding` text stays); level bars still move, since they show input. |
| Contrast | text 4.5:1 on its ground (§1.1); non-text 3:1: `dictate` 3.57 on white, `command` is never used alone on light; `command_text` carries the light command mode. |
| Colour | mode is always also a word (`Dictate`, `Command`) and a glyph state; a badge always has a row in the popover that names it. |
| Targets | popover rows at least 26 pt high; controls at least 26 pt. |

## 9. Prototype

`prototypes/v3.html` shows: the icon and popover; hold buttons for Right ⌥ and Right ⌘ with the 150 ms rule
and the tap; every HUD state in §3.3 from the state switcher; the icon states and badges; each error
in §7 as a toggle; Settings with all eight panes (Keybindings records keys, shows the conflict and
the warning, and can Replace); Welcome with live permissions and a model download; light and dark.
Simulated: speech (scripted phrases), latency numbers, System Settings (grants after 1.5 s), the
desktop and its windows.

## 10. Out of scope for v1

- Voice editing and spoken punctuation (`voice-control.md` §9).
- Windows: none beyond Settings and Welcome. The rest of the UI is the popover, the HUD and the icon.
- Sparkle or any update UI (`jisuno.md` §10, round 4.16).

## 11. Conflicts and gaps in the signed-off docs

| # | Topic | Source A | Source B | Resolution (round 6) |
|--|--|--|--|--|
| 1 | Secure input copy | `jisuno.md` §10.7: `Secure input on: keys paused` | `keybindings.md` §8: `Secure input on (<app>) · keys paused` | Resolved: `Secure input on (<app>) · keys paused` everywhere (round 6, item 5) |
| 2 | `partial_interval_ms` | v2 prototype | not in `jisuno.md` §4 | Resolved: not shown; not in the file list (round 6, item 9) |
| 3 | Theme names | `voice-control.md` §2 examples: `jisuno-dark`, `jisuno-light` | inkuno: `Dark`, `Light` (and `Quiet Dark` legacy) | Resolved: `jisuno-dark`, `jisuno-light` (round 6, item 9) |
| 4 | Whisper | prototypes v1, v2 list `whisper-small-en` | `jisuno.md` §10.2: whisper dropped | Resolved: dropped (round 6, item 9) |
| 5 | `launch_at_login` | `jisuno.md` §4: "login item" | (no key name) | Resolved: `login_item`, as in `settings.schema.json` (round 6, item 6) |
| 6 | Performance targets | v2 prototype: cold load ≤ 1.5 s; memory warm < 1 GB, unloaded < 60 MB | `jisuno.md` §6, §6.1: no such targets | Resolved: targets added to `jisuno.md` §6.1 and §5.2 here (round 6, item 3); warm memory raised to < 1.2 GB (round 9) |
| 7 | `language` values | `jisuno.md` §4: key only | none | Resolved: `auto` only (round 6, item 9) |
| 8 | Bluetooth and missing-device copy | `jisuno.md` §10.10: "explains", "a HUD note" | none | Resolved: new copy approved (round 6, item 9) |
| 9 | Model download failure, v2 size | `jisuno.md` §9: ~650 MB (v3 only) | none | Resolved: v2 size shown as `optional download` (round 6, item 9) |
| 10 | `show_latency` | v1 and v2 prototypes show latency | signed docs: one-line result | Resolved: off by default (round 6, item 9) |

## 12. Decisions (signed off in round 6)

All accepted as written (round 6, item 9), except fonts (round 6, item 2).

- Fonts: macOS system fonts, nothing bundled (§1.2).
- `cursor` HUD position is the mouse pointer, not the text caret.
- First run is detected by a missing `~/.config/jisuno/settings.json`.
- Mic does not open when the model is missing or no mic is present; the HUD says so after the 150 ms hold.
- `theme.json` `appearance`: `system` follows macOS; `fixed` uses `name`. Theme names `jisuno-light`, `jisuno-dark`.
- With `hud: off`, failures show only in the popover and icon badge; no HUD line.
- Recent rows copy on click. Recent holds commands too, tagged `failed` when a step fails.
- Popover shows model and permissions and no workspace starter (v2 had one; the brief does not list it).
- Settings shows Commands and Workspaces read-only; the file is the source (`jisuno.md` §1: "a view over them").
- `Set to default` per command; no global reset.
- Pane deep links (`Privacy_Microphone`, `Privacy_Accessibility`, `Privacy_ListenEvent`) are unverified on macOS 27.3; check before the Welcome window is built.
- Tones: the v2 frequencies, not measured.
- Notch HUD on a Mac without a notch: under the menu bar, centred (the same as the notch placement).
- Popover footer caption `Recent is kept in memory until you quit` is new copy, approved in round 6.
- Menu bar icon: listening colours on a non-template image (macOS draws template icons in the menu bar ink). Check on the reference Mac.
- New copy approved in round 6: the *new* strings in §7, H16, H17, the Bluetooth warning, the popover footer caption, and the Welcome captions (`Checked live…`, `Written to ~/.config/jisuno/`).

## 13. Decisions and open items (round 7)

Round 7 adds Linux (Hyprland on Wayland), the pill HUD, the Settings card layout, pause and resume, the second ASR
family (Nemotron), and the colour tokens of `tokens.rs`. Each item is a decision unless marked open.

1. Linux is a product target next to macOS: Hyprland on Wayland, x86_64 and aarch64, same GPUI views. Other
   compositors are not supported. `jisuno.md` §1 and §10 record the decision.
2. Linux keys come from Hyprland binds that run `jisuno ctl <action>`. The app reads no keys there. Esc and
   Return are bound only while listening or confirming. `jisuno setup hyprland` writes the binds to
   `~/.config/hypr/jisuno.conf`; the user adds the `source` line. Jisuno never edits `hyprland.conf`.
3. The HUD is the pill (§3) on both platforms. On Linux it is a layer-shell overlay (namespace `jisuno-hud`).
   The popover is a layer-shell panel anchored under Waybar. Settings and Welcome are normal windows.
4. Linux status: no tray. The app writes `$XDG_RUNTIME_DIR/jisuno/status.json` on each change and sends
   `SIGRTMIN+8` to Waybar. Classes: `idle`, `dictate`, `command`, `loading`, `error`, with `warning` or `secure`.
5. Palettes: `jisuno-dark` (default) and `jisuno-light`, values in §1.1. Accents: violet dictate, cyan command.
6. Pause and resume: ⌃⌥P (`voice.pause`, listening context) on both platforms, in hands-free sessions only. Audio
   is not sent while paused, and the dictation limit stops. Esc cancels, ⌃⌥Space ends and transcribes. HUD H19.
7. `hud_confidence` (default on) gates the confidence badge and the low-confidence word marks. Bands 0.90 and 0.70.
8. Settings: 860 × 580, sidebar 208, cards (§5). The streaming latency card is display only until the intent is
   wired.
9. Second ASR family: Nemotron Speech Streaming 0.6B int8 (`nemotron-speech-streaming-en-0.6b-int8`), cache-aware,
   latencies 80, 160, 560 and 1120 ms. Default 560 ms, provisional. Only the chosen graph is loaded. Weights under the
   NVIDIA Open Model License (`MODELS_NOTICE.md`). Parakeet v3 stays the default.
10. Pause-split default is 0.5 s (was 0.2 s). The 0.2 s cut split phrases mid-word and decoded them empty; PERF.md
    has the measurements.
11. New copy (round 7): `Paused`, `⌃⌥P to resume · esc to cancel`; the Linux notice
    `Hotkeys are not set up · run jisuno setup hyprland` (shown only where Hyprland is running, otherwise once as
    a notice); Welcome on Linux: steps Microphone, Text insertion (install `wtype`), Hotkeys (`jisuno setup
    hyprland`, Copy button), Speech model, Try it ("Hold Right Alt and speak").
12. Linux Keybindings pane: read only, with a **Write Hyprland config** button that runs the generator.

Open items (for the owner; not done in the docs):

- Resolved: `crates/jisuno-logic/defaults/theme.json` carries the token accents `#8b5cf6` (dictate) and `#06b6d4`
  (command), matching `tokens.rs`. The code still treats these as unset.
- Resolved: the 800 × 520 `SETTINGS_W`/`SETTINGS_H` constants are gone. The Settings window is 860 × 580
  (`SETTINGS_WINDOW_W` × `SETTINGS_WINDOW_H`).
- The Nemotron mirror asset names: `setup.rs` expects `nemotron-encoder-80ms.int8.onnx` and similar, and
  `export-nemotron.yml` publishes `nemotron-en-0.6b-<file>`. They must match before a download from the release works.
- `crates/jisuno-asr/PERF.md` still quotes the old 0.2 s pause (its lines 164 and 195). It is under `crates/`, so
  it was not edited in round 7. The Nemotron rows there are pending.
