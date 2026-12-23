#!/usr/bin/env python3
"""The macOS app icon: the Jisuno wave in white on violet.

Draws a 1024 px master (4x supersampled) and writes packaging/AppIcon.icns.
The bars are the ones in crates/jisuno-platform/src/status_item.rs, so the app
icon, the bar icon and the windows show the same mark. Needs Pillow.
"""

from pathlib import Path

from PIL import Image, ImageDraw

SIZE = 1024
SS = 4

# macOS icon grid: an 824 px body with a 185 px radius in a 1024 px canvas.
BODY = 824
RADIUS = 185

TOP = (0x8B, 0x5C, 0xF6)
BOTTOM = (0x5B, 0x21, 0xB6)
WAVE = (255, 255, 255, 255)

# (x, half height) of each bar on the 16 px icon grid.
BARS = [(2.0, 1.5), (5.0, 4.0), (8.0, 6.0), (11.0, 3.5), (14.0, 1.5)]
STROKE = 1.4
WAVE_SIZE = 640  # px of the 1024 canvas that the 16 px grid covers


def main():
    big = SIZE * SS
    inset = (SIZE - BODY) // 2 * SS
    end = big - inset

    gradient = Image.new("RGB", (1, big))
    for y in range(big):
        t = min(1.0, max(0.0, (y - inset) / (end - inset)))
        gradient.putpixel((0, y), tuple(round(a + (b - a) * t) for a, b in zip(TOP, BOTTOM)))

    mask = Image.new("L", (big, big), 0)
    ImageDraw.Draw(mask).rounded_rectangle([inset, inset, end, end], radius=RADIUS * SS, fill=255)
    icon = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    icon.paste(gradient.resize((big, big)), (0, 0), mask)

    draw = ImageDraw.Draw(icon)
    unit = WAVE_SIZE * SS / 16
    cap = STROKE * unit / 2
    for x, half in BARS:
        cx = big / 2 + (x - 8) * unit
        reach = half * unit + cap
        box = [cx - cap, big / 2 - reach, cx + cap, big / 2 + reach]
        draw.rounded_rectangle(box, radius=cap, fill=WAVE)

    out = Path(__file__).resolve().parent.parent / "AppIcon.icns"
    icon.resize((SIZE, SIZE), Image.LANCZOS).save(out)
    print(f"wrote {out}")


if __name__ == "__main__":
    main()
