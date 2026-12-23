#!/bin/bash
# Open the panel of APP on this Mac, use it, and take pictures of the screen.
set -ux
app="$PWD/$1"; out="$2"; mkdir -p "$out"
bin="$app/Contents/MacOS/jisuno"; log=~/Library/Logs/Jisuno/jisuno.log
xattr -dr com.apple.quarantine "$app" || true
shot() { screencapture -x "$out/$1.png"; echo "--- $1" >> "$out/steps.log"; tail -3 "$log" >> "$out/steps.log"; }
for i in $(seq 1 60); do echo "background line $i lorem ipsum dolor sit amet lorem ipsum dolor sit amet"; done > /tmp/bg.txt
open -a TextEdit /tmp/bg.txt; sleep 4
cat > /tmp/click.swift <<'SW'
import CoreGraphics
import Foundation
let a = CommandLine.arguments
let p = CGPoint(x: Double(a[1])!, y: Double(a[2])!)
for t in [CGEventType.mouseMoved, .leftMouseDown, .leftMouseUp] {
    CGEvent(mouseEventSource: nil, mouseType: t, mouseCursorPosition: p, mouseButton: .left)!.post(tap: .cghidEventTap)
    usleep(120000)
}
SW
swiftc -o /tmp/click /tmp/click.swift
open -g "$app"; sleep 8
"$bin" ctl menu; sleep 3; shot 1-panel
/tmp/click 620 600; sleep 2; shot 2-click-below
"$bin" ctl menu; sleep 3; /tmp/click 600 382; sleep 2; shot 3-click-inside
/tmp/click 100 700; sleep 2; shot 4-click-desktop
/tmp/click 776 15; sleep 3; shot 5-click-menu-bar-icon
/tmp/click 776 15; sleep 3; shot 6-click-icon-again
/tmp/click 776 15; sleep 3; shot 7-open
/tmp/click 700 463; sleep 3; shot 8-click-quit
pgrep -fl MacOS/jisuno >> "$out/steps.log" || echo "app has quit" >> "$out/steps.log"
cp "$log" "$out/app.log"
