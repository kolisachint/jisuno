#!/bin/bash
# Open the panel of APP on this Mac, use it, and take pictures of the screen.
set -ux
app="$PWD/$1"; out="$2"; mkdir -p "$out"
bin="$app/Contents/MacOS/jisuno"; log=~/Library/Logs/Jisuno/jisuno.log
xattr -dr com.apple.quarantine "$app" || true
shot() { screencapture -x "$out/$1.png"; echo "--- $1" >> "$out/steps.log"; tail -3 "$log" >> "$out/steps.log"; }
for i in $(seq 1 60); do echo "background line $i lorem ipsum dolor sit amet lorem ipsum dolor sit amet"; done > /tmp/bg.txt
open -a TextEdit /tmp/bg.txt; sleep 4
open -g "$app"; sleep 8
"$bin" ctl menu; sleep 3; shot 1-panel
osascript -e 'tell application "System Events" to key code 53'; sleep 2; shot 2-after-esc
"$bin" ctl menu; sleep 3; shot 3-again
osascript -e 'tell application "TextEdit" to activate'; sleep 2; shot 4-other-app
"$bin" ctl menu; sleep 3
osascript -e 'tell application "System Events" to click at {620, 600}'; sleep 2; shot 5-click-below
"$bin" ctl menu; sleep 3
osascript -e 'tell application "System Events" to click at {700, 463}'; sleep 3; shot 6-click-quit
pgrep -fl MacOS/jisuno >> "$out/steps.log" || echo "app has quit" >> "$out/steps.log"
cp "$log" "$out/app.log"
