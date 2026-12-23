# Dictation

## Hold, speak, let go

1. Hold **Right Option** (Right Alt on Linux).
2. Speak.
3. Let go. The text goes into the app that had the cursor when you pressed the key.

The mic opens as soon as you press the key, so the first words are not lost. If the model is not
in memory, it loads while you speak, and the overlay says so. See [Models](models.md).

## Hold rules

- **Minimum 150 ms.** A release sooner than 150 ms is a tap. The audio is discarded, nothing is
  transcribed, no overlay appears, and a model load started by that press is cancelled.
- **Hold alone.** A hold counts only if no other key is pressed during it. If you press another key, the hold is
  dropped: the audio is discarded and the key combination reaches the app as usual.

You can use another right-side modifier. See [Keybindings](keybindings.md).

## Length limit

A dictation stops after 2 minutes (`dictation_limit_s`, default `120`), and the text goes in as if you had let go.
The overlay counts down the last 15 seconds.

## Cancel

Press **Esc** while Jisuno listens. The dictation is discarded and nothing is inserted. Outside a dictation, the
other apps get Esc as usual.

## Where the text goes

- **Paste (the default on macOS).** Jisuno saves the clipboard, pastes the text, and puts the clipboard back
  (`restore_clipboard`).
- **Type (the default on Linux).** Jisuno types the text as key events. It also does this for the apps in
  `insert_type_apps`, and when the clipboard does not work.
- **Nowhere to go.** The text belongs to the app that had the cursor when you pressed the key. If that app is gone when
  the text is ready, nothing is inserted. The text waits in Recent, and the overlay says so.

## Recent

The panel lists your last five dictations, with the colours of the unsure words. Click one to copy it. They are kept
in memory only and are gone when you quit.

## Password fields

On macOS, an open password field keeps all keys to itself. The hold key cannot work until it closes. The overlay and
the panel name the app, and the menu bar icon gets a red dot.

## Microphone

Choose the mic in **Settings → Audio**. The default is the system input (`input_device`:
`system`). A named device must match the name your system shows for it. Jisuno opens the device when a
hold starts.

- **Bluetooth.** Audio from Bluetooth headsets is compressed and arrives later. The overlay shows
  `Bluetooth mic: lower quality, more delay` once for each device. The built-in microphone gives better text.
- **Missing device.** If the chosen device is not connected, Jisuno uses the system input and says so.
- **Test.** The **Test** button in the same place shows the level for two seconds. Nothing is recorded.

## Live text

With `partials` set to `true` (default), the overlay shows text while you speak. With Nemotron (the default
model) words appear chunk by chunk, every `model_latency_ms` (560 ms by default); Jisuno asks for new
words every 100 ms, so each chunk shows as soon as it is decoded. A lower `model_latency_ms` (80 or 160)
shows words sooner at some cost in accuracy and CPU. With Parakeet the overlay
shows text once a phrase is finished. A phrase ends at a
pause of about 0.5 s after at least 1 s of speech, so Parakeet text appears at pauses, not word by word.
A shorter cut (0.2 s) split phrases mid-word and decoded them empty, so 0.5 s is the default.
Speech with no pause for 8 s is cut anyway, so text still appears during a long burst. The live text
is only a preview. Only the final text is inserted, when you release the key.
Set `partials` to `false` in **Settings → General** to see only the level and the final result.

## Spacing between dictations

Dictations into the same app read as one text. Jisuno adds one space before a dictation when:

- the previous dictation went to the same app less than 60 seconds ago,
- that text did not end in a space or line break, and
- the new text does not start with `.`, `,`, `;`, `:`, `!`, `?`, `)`, `'` or `"`.

## How sure Jisuno is

Each word has one of three looks, in the overlay and in Recent:

| Word | Look | Score of the model |
|---|---|---|
| Sure | white | 0.7 or more |
| Slightly unsure | yellow | 0.5 to 0.7 |
| Very unsure | red and underlined | under 0.5 |

Read the red words first. The number on the overlay, such as `90%`, is the score of the whole text. On a light panel,
yellow turns to amber so that it can be read. `hud_confidence` set to `false` turns the marks and the number off.

## The overlay and the sounds

- The overlay is a dark pill. The circle on the left shows the state: violet while Jisuno listens, a blue ring while
  it works, green when the text is in, red when something is wrong. A problem that you can fix has its button on the
  pill.
- Live text shows under it. It grows to about ten lines, then scrolls.
- `hud` sets where it shows (**Settings → General → Position**):
  - `caret` (Text cursor, the default): next to the text cursor, never over the line you write. Apps that do not
    tell where their cursor is get the `notch` position. On Linux this is the top of the screen.
  - `notch` (Top): under the notch, or under the menu bar on a Mac without one.
  - `cursor` (Mouse): under the mouse pointer.
  - `off`: only problems show.
- Only the pill itself takes clicks. A click beside it reaches the window below.
- A short tone plays on start, stop and cancel. `sounds` set to `false` turns them off.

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

**Settings → General → Dictionary → Edit** opens `settings.json` with the dictionary in it
(it adds an empty one if the file has none). Save the file and the next dictation uses it. Keys match
whole words in any case (`jisu no` also matches `Jisu-no`, never `jisunot`), and a longer key wins over a
shorter one inside it. The replacement is written exactly as you typed it. The dictionary changes the
inserted text and Recent; the live text still shows what the model heard. It does not teach the
model new words, so a word it hears differently each time needs a key for each spelling.

The opt-in setting `dictation_cleanup` (`settings.json`, off by default; no Settings control yet) turns
spoken punctuation into punctuation ("comma", "colon", "semicolon", "question mark", "exclamation mark",
"full stop"), "new line" and "new paragraph" into line breaks, and removes the filler words "um", "uh",
"uhm" and "erm". Matching is on whole words, so "commas" or "umbrella" are kept. The bare word "period" is
not converted because it is often a noun; say "full stop". Capitalisation is not changed.
