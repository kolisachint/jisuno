# Jisuno: app UI

Status: current. It follows round 11 in `jisuno.md` §10 and the prototype `prototype/jisuno-v6.html`.
For exact values and words, the code wins: `crates/jisuno-ui/src/tokens.rs` (colours, sizes),
`status_model.rs` (what needs you), `hud_model.rs` (overlay), `setup_model.rs` and `settings_model.rs`.

## 0. Principles

1. **Dictation only.** Hold the key, speak, let go. No voice commands, no command key, no hands-free mode.
2. **Nothing is asked at launch.** A question comes only when the user presses its button.
3. **What works is not asked for again.** A running key tap, or a key press that arrives, is the proof.
4. **Every problem carries its fix** as a button, not as directions.
5. **The same on macOS and Omarchy:** one mark, one icon set, one menu, the same words.
6. **Colour has a meaning.** Violet: listening, or a main button. Green: done. Orange: needs you. Yellow and red:
   unsure words. Nothing else has a colour.

## 1. Tokens

### 1.1 Colour

| Token | `jisuno-light` | `jisuno-dark` | Use |
|--|--|--|--|
| `bg` | `#ffffff` | `#15131f` | windows |
| `panel` | `#fbfaff` | `#1d1a2b` | cards |
| `ground` | `#f3f1f9` | `#0f0d18` | Settings sidebar |
| `border` | `#e6e2f0` | `#2d2940` | hairlines |
| `text` | `#1c1a26` | `#ece9f5` | text |
| `soft` | `#625d73` | `#9b96ad` | second lines |
| `selected` | `#ece6fd` | `#2e2550` | the selected row |
| `ok` | `#1f7a4a` | `#4ade80` | done |
| `warning` | `#9a5b00` | `#fbbf24` | needs you |
| `caution` | `#c4314b` | `#ff7b8a` | errors |
| accent text | `#6d28d9` | `#c4b5fd` | accent as text or glyph, at least 4.5:1 |

The accent fill is `#8b5cf6` (`accent_dictate` in `theme.json`). A main button is `#7c3aed` with white text. The
overlay is always dark: `#141122` at 94 %, text `#f5f3ff`, soft `#9e98b5`, chip `#26213a`.

**Words** by score: 0.70 and up is white. 0.50 to 0.70 is yellow (`#fbbf24`). Under 0.50 is red (`#f87171`) with an
underline, so the levels do not depend on colour alone. The score badge is neutral. Recent keeps the marks; on a
light panel, yellow is the amber `warning`.

### 1.2 Type

| Role | Size / line |
|--|--|
| Display | 20 / 26 |
| Title | 15 / 22 |
| Body | 13 / 18 |
| Caption | 12 / 16 |
| Mono | 12 / 18 |
| Key cap | 11 / 14 |

SF Pro and SF Mono on macOS, Inter and JetBrains Mono on Linux. No font files are bundled.

### 1.3 Space

4 px grid. Controls are at least 26 px high. Radii: key cap 4, control 6, button 7, notice 8, window 14.

### 1.4 Icons

- **The wave** (five bars) is Jisuno: app icon, bars, panel, Setup, Settings.
- **The microphone** means recording only.
- Line icons use one grid (16 px), one stroke (1.4 px) and round ends (`jisuno-ui/src/icons.rs`). No text symbols
  or emoji as icons.

## 2. Bar icon and menu

| Icon | Meaning |
|--|--|
| Wave | ready |
| Pale wave | the model is not in memory; it loads on the next hold |
| Wave in a violet circle | listening |
| Turning ring | working on your words, or loading |
| Orange dot | needs you; open the panel |

The icon never changes width. Left click opens and closes the panel. Right click opens the menu, and **Quit
Jisuno is its last row**. Hover shows the state in words. macOS draws the icon in the menu bar's colour.

On Omarchy the icon and the panel are a bar plugin (`crates/jisuno/omarchy-plugin`) made with Omarchy's own bar
button and panel, so place, Esc, outside click and theme come from the bar. When Jisuno is not running, the
panel has a Start button.

## 3. Overlay

One pill, always dark, that never takes focus and lets clicks through outside it.

### 3.1 Place

`hud` in `settings.json`: `caret` (default, at the text cursor), `notch` (top centre), `cursor` (beside the
mouse), `off`. An app that does not report its text cursor gets the top centre. On Linux it is a layer-shell
surface.

### 3.2 Time and sound

- It shows after 150 ms of holding. A shorter press is a tap: nothing shows, nothing sounds.
- The last 15 s before the dictation limit count down.
- Tones: start, stop and cancel, under 120 ms each (`sounds`).

### 3.3 States

| State | Shows | Stays |
|--|--|--|
| Listening | microphone, wave, `Listening…`, the live words | until key-up |
| Loading under your speech | a load bar along the bottom | until the model is ready |
| Processing | a turning ring | until the text is in |
| Inserted | a check, `Inserted 9 words`, the score, the time if `show_latency` | about 1 s |
| Cancelled | `Cancelled` | about 1 s |
| Problem | what is wrong, and its button | longer, so there is time to press |
| Notes | Bluetooth microphone, missing microphone, a mistake in a file | under the row |

## 4. Panel

Opens from the bar icon. From top to bottom: the state in one word and one sentence; a card for what is missing,
with one button for each item (only when something is missing); the last five dictations; the model row; Settings
and Quit. A click on a dictation copies it. Recent lives in memory only.

## 5. Settings

Seven panes: General, Audio, Model, Keys, Appearance, Permissions (Omarchy or Hyprland on Linux), Advanced. Every
control writes its file at once, and a change in a file shows in the window. The controls are listed in
[`docs/user/src/settings.md`](../user/src/settings.md).

- Search finds a row in any pane. Zoom is 70 % to 200 %.
- Keys: on macOS, click a key and press the new one. A key that another command has names that command and
  offers **Use it here**. On Linux, Hyprland owns the keys, so the pane opens the file.
- A failed download shows its reason under the model card until the next try.

## 6. Setup

Opens on the first run and from Settings → Permissions → Open setup. One step is open at a time. A step that is
already done shows as done.

| Step | macOS | Omarchy | Plain Hyprland |
|--|--|--|--|
| 1 | Speech model | Speech model | Speech model |
| 2 | Microphone | Dictation key: **Connect** | Dictation key: write the file, add one line |
| 3 | Accessibility | Try it | Try it |
| 4 | Try it | | |

The download goes on in the background while the user does the next step. Linux has no question for the
microphone. The text tools step shows only when `wtype` or `wl-clipboard` is missing.

Rules for macOS:

- Two permissions. The key tap is a default tap, which needs Accessibility; Input Monitoring is not asked for.
- macOS asks for the microphone once. After "Don't Allow", the button opens System Settings.
- When Accessibility goes off under a running tap, the tap stops at once.
- A build without a stable signature loses its permissions with each update. The panel then opens once and asks
  again. Before it asks, Jisuno clears its own old Accessibility entry, because an old entry can show the switch as
  on while it does nothing.

Rules for Omarchy:

- **Connect** writes the adapter `omarchy-dictation-jisuno`, `shortcuts.lua` and the bar item, remembers the tool
  that had the key, switches Omarchy's dictation to Jisuno and reloads. **Undo** gives the key back.
- When the user picks another tool in Omarchy later, the panel names it and offers the key back. Nothing asks at
  launch.

## 7. Problems

| Problem | Words on the overlay | Button |
|--|--|--|
| Microphone off | `The microphone is off for Jisuno` | Turn on |
| Accessibility off | `Accessibility is off. The text is in Recent` | Turn on |
| No microphone | `No microphone found` | |
| Model missing | `The speech model is missing` | Download |
| Linux text tools missing | names the tool | Install |
| No app took the text | `No app took the text. It is in Recent` | |
| Secure Input (macOS) | `Key paused: <app> has a password field open` | |

## 8. Mistakes in a file

A settings file with a mistake is not used: the values from before stay, or the defaults at launch. The overlay
shows the file, line and reason once. Settings → Advanced shows them until the file is fixed. Keys that older
versions wrote are skipped without an error.

## 9. Not tested on a real machine

The macOS permission flow (§6) comes from the code, Apple's documentation and forum reports. The Omarchy
connection was tested with Omarchy's own scripts and stand-ins for Hyprland and the bar.
