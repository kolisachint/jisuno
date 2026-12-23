# Permissions

macOS only. On Linux nothing asks: see [Linux](linux.md).

Jisuno needs two permissions:

| Permission | Why |
|---|---|
| Microphone | Hears you while you hold the key. |
| Accessibility | Sees the hold key, and types your words into the app you use. |

Jisuno asks for nothing when it starts. Each question comes only when you press its button, and a permission that
works is never asked for again.

## The first run

The Setup window opens. It goes one step at a time:

1. **Speech model.** Choose one and press **Download**. You can go on while it downloads.
2. **Microphone.** Press **Allow the microphone**, then **Allow** in the macOS question.
3. **Accessibility.** Press **Turn on Accessibility**. macOS opens System Settings. Turn on the switch for Jisuno.
   Setup sees the change by itself. No restart.
4. **Try it.** Hold Right Option, speak, let go. The text shows in the box.

To see Setup again, open **Settings → Permissions → Open setup**.

## When one is off

The menu bar icon gets an orange dot. The panel shows what is missing, with one button for it. The overlay says the
same when you hold the key.

- **Microphone off:** Jisuno cannot hear you. macOS asks only once, so after a "Don't Allow" the button opens the
  page in System Settings.
- **Accessibility off:** the hold key does nothing. If it goes off while you speak, the text waits in Recent.

## After an update

macOS ties a permission to the signature of the app. A release that is not signed with a Developer ID looks like a
new app after each update, so macOS forgets what you allowed. Jisuno then opens its panel once and asks again, with
one button for each permission.

## Turn one off

Quit Jisuno first, then use the switch in System Settings. Some macOS versions can stop taking keys for a moment
when Accessibility goes off under a running app. Jisuno stops reading keys at once when it sees that.
