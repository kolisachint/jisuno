#!/bin/bash
# Open the panel of APP on this Mac and take pictures of the screen.
set -ux
app="$PWD/$1"; name="$2"; mkdir -p shots
bin="$app/Contents/MacOS/jisuno"
xattr -dr com.apple.quarantine "$app" || true
# A light, patterned page behind the panel, so a frame or a shadow shows.
printf '%s\n' "$(for i in $(seq 1 60); do echo "background line $i  lorem ipsum dolor sit amet lorem ipsum dolor sit amet lorem ipsum dolor sit amet lorem ipsum"; done)" > /tmp/bg.txt
open -a TextEdit /tmp/bg.txt; sleep 4
osascript -e 'tell application "TextEdit" to set bounds of front window to {0, 25, 1900, 1050}' || true
open -g "$app"; sleep 8
screencapture -x "shots/$name-0-start.png"
"$bin" ctl status; "$bin" ctl menu; sleep 3
screencapture -x "shots/$name-1-panel.png"
osascript -e 'tell application "System Events" to key code 53'; sleep 2
screencapture -x "shots/$name-2-after-esc.png"
"$bin" ctl menu; sleep 3
screencapture -x "shots/$name-3-again.png"
osascript -e 'tell application "TextEdit" to activate'; sleep 2
screencapture -x "shots/$name-4-other-app.png"
"$bin" ctl menu; sleep 2
"$bin" ctl settings; sleep 3
screencapture -x "shots/$name-5-settings.png"
"$bin" ctl quit
cp ~/Library/Logs/Jisuno/jisuno.log "shots/$name.log"; rm -f ~/Library/Logs/Jisuno/jisuno.log
cat "shots/$name.log" | tail -80
sleep 2; pgrep -fl jisuno || true
