# Introduction

Jisuno is a dictation tool for macOS and Linux (Omarchy and Hyprland on Wayland).

There is one way to use it: **hold Right Option (Right Alt on Linux), speak, let go.** The text goes in at the
cursor. Esc cancels.

It has no voice commands and no hands-free mode. The microphone opens when you press the key and closes when you
let it go.

A small overlay shows the microphone level, the words as you speak them, and how sure Jisuno is of them: white
words are sure, yellow ones slightly unsure, red ones very unsure. On macOS Jisuno lives in the menu bar. On
Omarchy it has an item in the bar.

## Local and offline

Speech recognition runs on your computer with Nemotron Speech Streaming 0.6B, or with Parakeet TDT 0.6B. Audio is
not sent anywhere. The model loads when you first speak and leaves the memory after 10 minutes without use. See
[Models](models.md).

## Privacy

- The last five dictations are kept in memory only, as Recent. They are gone when you quit.
- There is no telemetry and no update check.
- The only network use is downloading the model.

## Limits

- macOS 13 or later, and Linux on Hyprland only.
- No wake word.
- No voice editing ("delete that"). Spoken punctuation and filler removal are off by default
  (`dictation_cleanup`). Otherwise you get the model's own punctuation and casing.

Next: [Install](install.md), then [Permissions](permissions.md) on macOS or [Linux](linux.md) on Omarchy and
Hyprland. Questions about privacy, memory and keys: [FAQ](faq.md).
