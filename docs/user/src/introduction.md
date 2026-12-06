# Introduction

Jisuno is a voice tool for macOS and Linux (Hyprland on Wayland). On macOS it lives in the menu bar; on Linux
it runs from Hyprland and shows its status in Waybar. It is one key away.

- **Dictate.** Hold Right Option, speak, release. The text goes into the app that has focus.
- **Command.** Hold Right Command, say a phrase such as "start working" or "focus terminal",
  release. Jisuno runs the steps you set for that phrase.

A small HUD (the notch or the cursor on macOS, the top of the screen on Linux, or off) shows the mode, the mic
level, live text, the confidence of recent words, model loading, and a one-line result. Short tones mark
start, stop and cancel on macOS.

## Local and offline

Speech recognition runs on your machine with the Parakeet TDT 0.6B model (ONNX), or optionally Nemotron
Speech Streaming 0.6B. Audio is not sent
anywhere. The model loads when you first need it and unloads after 10 minutes of no use by
default. See [Models](models.md).

## Privacy

- The last 5 transcripts are kept in memory only, as Recent. They are gone when you quit.
- There is no telemetry.
- The only network use is downloading the model. There is no update check. Updates are manual.

## Limits in version 1

- macOS, and Linux on Hyprland only.
- No wake word. The mic opens only while you hold a key or a hands-free session is running.
- No voice editing ("delete that"). Spoken punctuation and filler removal are opt-in (`dictation_cleanup`,
  off by default). Otherwise the model's own punctuation and casing are used as they come.

Next: [Install](install.md), then [Permissions](permissions.md). Questions about privacy, memory and keys: [FAQ](faq.md).
