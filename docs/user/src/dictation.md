# Dictation

## Dictate with a hold

1. Hold **Right Option** (the Option key on the right side of the keyboard).
2. Speak.
3. Release. Jisuno transcribes and inserts the text into the app that had focus when you pressed
   the key.

The mic opens as soon as you press the key, so the first words are not lost. If the model is not
loaded, loading starts at key-down and runs while you speak. The HUD shows a thin load bar. See
[Models](models.md).

## Hold rules

- **Minimum 150 ms.** A release sooner than 150 ms is a tap. The audio is discarded, nothing is
  transcribed, no HUD appears, and a model load started by that press is cancelled.
- **Hold alone.** A hold counts only if no other key is pressed during it. If you press another
  key, the hold is dropped: the audio is discarded and the key combination reaches the app as
  usual. For example, Right Command + C copies in the app, and Jisuno does nothing.
- **First hold key wins.** While Right Option is held, pressing Right Command does not switch
  mode and does not end the hold. Releasing Right Option ends the utterance.

Hold keys are the right-side Option and Command keys by default. You can rebind them. See
[Keybindings](keybindings.md).

## Hands-free

Press **⌃⌥Space** (Control, Option, Space) to start hands-free dictation without holding a key.

- It ends after 500 ms of silence (`hands_free_silence_ms`), or when you press ⌃⌥Space again.
- Press **Esc** to cancel. Nothing is inserted.
- Press **⌃⌥P** (Control, Option, P) to pause. The HUD shows `Paused`. Audio is not sent to the
  model while paused, and the dictation time limit stops. Press ⌃⌥P again to resume. Esc cancels, and
  ⌃⌥Space ends the session and transcribes what was said before the pause. Pause works only in a
  hands-free session. During a hold it does nothing.
- The HUD has pause and stop buttons. Click them to use a hands-free session without the keyboard.

## Length limit

Dictation, hands-free included, is capped at 2 minutes (`dictation_limit_s`, default `120`).
The HUD counts down the last 15 seconds (`0:15 left`). At the cap, Jisuno stops and transcribes,
as if you had released the key.

## Cancel

Press **Esc** while Jisuno is listening. The utterance is discarded and nothing is inserted. Esc
is taken from the app only while Jisuno is listening or waiting for a command confirmation.
Otherwise the app gets Esc as usual.

## Where the text goes

- **Paste (default).** Jisuno saves the clipboard, pastes the text, and restores the clipboard
  (`restore_clipboard`, default on).
- **Typing.** Jisuno types the text as key events. It does this for apps listed in
  `insert_type_apps`, and when the clipboard write fails.
- **Focus lost.** The text goes to the app that had focus at key-down. If that app quit or its
  window closed before key-up, nothing is inserted anywhere else. The text stays in Recent, and
  the HUD says `Focus lost: text in Recent`.

## Recent

The last 5 transcripts are listed in Recent in the menu bar popover. They are held in memory only
and are gone when you quit.

## Secure input

A password field, or an app that holds Secure Event Input, blocks keyboard events. While this is
on, holds cannot fire.

- The menu bar icon shows a lock badge, and the popover names the app that holds the keyboard.
- The HUD says `Secure input on (<app>) · keys paused`, once per app per session.

## Microphone

Choose the mic in **Settings → Audio**. The default is the system input (`input_device`:
`system`). A named device must match the name macOS shows for it. Jisuno opens the device when a
hold starts.

- **Bluetooth.** If the input's name contains "Bluetooth", "AirPods" or "Beats", Jisuno shows a
  warning: audio is compressed and latency is higher. Use the built-in microphone for dictation. The
  HUD shows `Bluetooth mic: lower quality, more latency` once for each device in a session.
- **Missing device.** If the chosen device is not connected, Jisuno uses the system input. The HUD
  shows `Mic "<name>" not found · using system input`.

## Live partials

With `partials` set to `true` (default), the HUD shows text while you speak. With Nemotron (the default
model) words appear chunk by chunk, every `model_latency_ms` (560 ms by default); Jisuno asks for new
words every 100 ms, so each chunk shows as soon as it is decoded. A lower `model_latency_ms` (80 or 160)
shows words sooner at some cost in accuracy and CPU. With Parakeet the HUD
shows text once a phrase is finished. A phrase ends at a
pause of about 0.5 s after at least 1 s of speech, so Parakeet text appears at pauses, not word by word.
A shorter cut (0.2 s) split phrases mid-word and decoded them empty, so 0.5 s is the default.
Speech with no pause for 8 s is cut anyway, so text still appears during a long burst. Partials need a warm
model. The partial text is only a preview. Only the final text is inserted, when you release the key.
Set `partials` to `false` in **Settings → General** to see only the level and the final result.

## Spacing between dictations

Dictations into the same app read as one text. Jisuno adds one space before a dictation when:

- the previous dictation went to the same app less than 60 seconds ago,
- that text did not end in a space or line break, and
- the new text does not start with `.`, `,`, `;`, `:`, `!`, `?`, `)`, `'` or `"`.

## HUD and sounds

- The HUD is a dark pill. The orb on the left shows the state. Then a 13-bar level meter, the label
  (`Dictate`, `Command`, `Paused`, `Processing…`, `Done`), and a confidence badge such as `98%` when the
  model reports one. Live text appears under the pill as words are confirmed. It wraps and grows to about
  ten lines, then scrolls; it keeps the newest text in view unless you scroll up, and a thin bar on the
  right shows where you are. The whole text of a session stays, up to the `dictation_limit_s` cap
  (at most 10 minutes). Words the
  model is unsure of are underlined. Set `hud_confidence` to `false` to hide the badge and the underline.
- Where the HUD appears is set by `hud`: `caret` (default), `notch`, `cursor` or `off`. Set it in
  **Settings → General** (Overlay → Position).
  - `caret` (Text cursor): next to the text cursor of the app you are typing in, just below the line, or
    just above it near the bottom of the screen, so it never covers the words you are writing. It opens
    where the cursor is when you start speaking and stays there for that session. Apps that do not report
    their text cursor to Accessibility (some terminals, games and web views) get the `notch` position
    instead. macOS only; on Linux `caret` uses the top of the screen.
  - `notch`: hangs 8 points below the notch on a Mac that has one. On a Mac without a notch it sits under
    the menu bar, centred.
  - `cursor` (Mouse): 24 points below the mouse pointer, centred.
  - On macOS the live text column is half the screen's width (420 to 960 points), so a large screen shows
    more words per line.
  - The HUD takes clicks and scrolling only on the pill itself (its buttons and the live text). A click
    elsewhere on the area under it reaches the window below.
- Short tones play on start, stop and cancel when `sounds` is `true` (default). Dictation and command
  mode use different tones.

## What dictation does not do

Jisuno does not edit text by voice ("delete that"). The model's own punctuation and casing are used.

## Personal dictionary

For words the model keeps getting wrong (names, product words, jargon), add them to `dictionary` in
`settings.json`: each key is what Jisuno writes today, each value is how it should be written.

```json
"dictionary": {
  "jisu no": "Jisuno",
  "cube control": "kubectl"
}
```

**Settings → General → Insertion → Dictionary → Edit** opens `settings.json` with the dictionary in it
(it adds an empty one if the file has none). Save the file and the next dictation uses it. Keys match
whole words in any case (`jisu no` also matches `Jisu-no`, never `jisunot`), and a longer key wins over a
shorter one inside it. The replacement is written exactly as you typed it. The dictionary changes the
inserted text and Recent; the live text in the HUD still shows what the model heard. It does not teach the
model new words, so a word it hears differently each time needs a key for each spelling.

The opt-in setting `dictation_cleanup` (`settings.json`, off by default; no Settings control yet) turns
spoken punctuation into punctuation ("comma", "colon", "semicolon", "question mark", "exclamation mark",
"full stop"), "new line" and "new paragraph" into line breaks, and removes the filler words "um", "uh",
"uhm" and "erm". Matching is on whole words, so "commas" or "umbrella" are kept. The bare word "period" is
not converted because it is often a noun; say "full stop". Capitalisation is not changed.
