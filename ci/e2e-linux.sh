#!/usr/bin/env bash
# End-to-end check of the Linux app (Hyprland target) on a headless sway.
#
# Starts sway with a headless output, a foot terminal running `cat > $OUT`,
# then `jisuno app` with a WAV fixture standing in for the microphone (dev
# build). Drives it through the control socket (`jisuno ctl`), takes grim
# screenshots of the HUD, and checks that the dictated text reaches the
# terminal. Exits non-zero on the first failed check.
#
# Requirements: sway, foot, wtype, grim, python3, cargo. A model directory
# (JISUNO_MODELS_DIR) with the parakeet model and a 16 kHz mono WAV fixture
# (JISUNO_E2E_WAV) whose transcript contains JISUNO_E2E_EXPECT.
#
# Usage:
#   JISUNO_MODELS_DIR=... JISUNO_E2E_WAV=... ci/e2e-linux.sh
#
# JISUNO_E2E_MODEL selects the model in settings.json (default: the settings
# default, Parakeet v3). Set it to nemotron-speech-streaming-en-0.6b-int8 to
# run the streaming model: the run then also requires a live PARTIAL in the
# listening HUD screenshot and the `latency 560 ms` line from `model status`.
# Use a separate JISUNO_E2E_OUT per run.
#
# Outputs (JISUNO_E2E_OUT, default $TMPDIR/jisuno-e2e): screenshots under
# shots/, the typed text in typed.txt, sway.log and the app log.

set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OUT_DIR="${JISUNO_E2E_OUT:-${TMPDIR:-/tmp}/jisuno-e2e}"
EXPECT="${JISUNO_E2E_EXPECT:-quadrangle}"
TMP_ROOT="${TMPDIR:-/tmp}"

die() {
    echo "e2e: $*" >&2
    exit 1
}

for tool in sway foot wtype grim python3 cargo; do
    command -v "$tool" >/dev/null 2>&1 || die "missing tool: $tool"
done
: "${JISUNO_MODELS_DIR:?set JISUNO_MODELS_DIR to the model directory}"
: "${JISUNO_E2E_WAV:?set JISUNO_E2E_WAV to the WAV fixture}"
[ -f "$JISUNO_E2E_WAV" ] || die "no WAV at $JISUNO_E2E_WAV"

rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR/shots"
RUN="$(mktemp -d "$TMP_ROOT/jisuno-e2e-run.XXXXXX")"

# Fresh runtime dir, home and config: no Welcome window (settings.json exists,
# so the first-run path is skipped) and no touching the real user config.
export XDG_RUNTIME_DIR="$RUN/xdg"
mkdir -m 700 -p "$XDG_RUNTIME_DIR"
export HOME="$RUN/home"
mkdir -p "$HOME/.config/jisuno"
case "${JISUNO_E2E_MODEL:-}" in
"")
    echo '{}' >"$HOME/.config/jisuno/settings.json"
    ;;
parakeet-tdt-0.6b-v3-int8 | parakeet-tdt-0.6b-v2-int8 | nemotron-speech-streaming-en-0.6b-int8)
    printf '{"model": "%s"}\n' "$JISUNO_E2E_MODEL" >"$HOME/.config/jisuno/settings.json"
    ;;
*)
    echo "e2e: unknown JISUNO_E2E_MODEL '$JISUNO_E2E_MODEL'" >&2
    exit 1
    ;;
esac
STREAMING=0
[ "${JISUNO_E2E_MODEL:-}" = nemotron-speech-streaming-en-0.6b-int8 ] && STREAMING=1
export OUT="$OUT_DIR/typed.txt"
unset DISPLAY

SWAY_PID=""
APP_PID=""
cleanup() {
    local status=$?
    [ -n "$APP_PID" ] && kill "$APP_PID" 2>/dev/null || true
    [ -n "$SWAY_PID" ] && kill "$SWAY_PID" 2>/dev/null || true
    wait 2>/dev/null || true
    cp "$HOME/.local/state/jisuno/jisuno.log" "$OUT_DIR/app.log" 2>/dev/null || true
    rm -rf "$RUN"
    if [ "$status" -eq 0 ]; then
        echo "e2e: PASS (screenshots in $OUT_DIR/shots)"
    else
        echo "e2e: FAIL (see $OUT_DIR)" >&2
    fi
    exit "$status"
}
trap cleanup EXIT

wait_for() {
    local what="$1" limit="$2"
    shift 2
    local end=$((SECONDS + limit))
    until "$@" >/dev/null 2>&1; do
        if [ "$SECONDS" -ge "$end" ]; then
            die "timed out waiting for $what"
        fi
        sleep 0.25
    done
}

# Log lines the app writes (stderr goes to the state log, see config.rs).
APP_LOG="$HOME/.local/state/jisuno/jisuno.log"
log_has() {
    [ -f "$APP_LOG" ] && grep -q -- "$1" "$APP_LOG"
}
count_in_log() {
    grep -c -- "$1" "$APP_LOG" 2>/dev/null || true
}

echo "e2e: building jisuno (app,dev)"
(cd "$ROOT" && cargo build --features app,dev -p jisuno)
BIN="${CARGO_TARGET_DIR:-$ROOT/target}/debug/jisuno"
[ -x "$BIN" ] || die "no binary at $BIN"

# --- sway: headless output, foot running `cat > $OUT`, focused ---
cat >"$RUN/sway.conf" <<EOF
output HEADLESS-1 resolution 1280x720 position 0 0
default_border none
default_floating_border none
exec foot sh -c "cat > '$OUT'"
EOF
echo "e2e: starting sway (headless)"
WLR_BACKENDS=headless WLR_RENDERER=pixman WLR_LIBINPUT_NO_DEVICES=1 \
    sway -c "$RUN/sway.conf" >"$OUT_DIR/sway.log" 2>&1 &
SWAY_PID=$!

wait_for "the wayland socket" 30 sh -c "ls '$XDG_RUNTIME_DIR'/wayland-* | grep -v '\\.lock\$' | head -1 | grep -q ."
WAYLAND_DISPLAY="$(basename "$(ls "$XDG_RUNTIME_DIR"/wayland-* | grep -v '\.lock$' | head -1)")"
export WAYLAND_DISPLAY
export SWAYSOCK
SWAYSOCK="$(ls "$XDG_RUNTIME_DIR"/sway-ipc.*.sock | head -1)"
wait_for "the foot window" 30 sh -c "swaymsg -t get_tree | grep -q '\"app_id\": \"foot\"'"
sleep 0.5
echo "e2e: foot is up on $WAYLAND_DISPLAY"

# --- jisuno app: fixture as the mic, control socket on XDG_RUNTIME_DIR ---
echo "e2e: starting jisuno app"
JISUNO_DEBUG_WAV="$JISUNO_E2E_WAV" \
    "$BIN" app >/dev/null 2>&1 &
APP_PID=$!
SOCK="$XDG_RUNTIME_DIR/jisuno/jisuno.sock"
wait_for "the control socket" 30 test -S "$SOCK"
wait_for "the app to answer" 15 "$BIN" ctl status
"$BIN" model warm >/dev/null
# `model status` prints the state on line 1; a latency line follows for a
# cache-aware model.
wait_for "the model to warm" 120 sh -c "[ \"\$('$BIN' model status | head -1)\" = warm ]"
if [ "$STREAMING" -eq 1 ]; then
    [ "$("$BIN" model status | sed -n 2p)" = "latency 560 ms" ] || die "model status has no latency line for nemotron"
fi
echo "e2e: model warm"

shot() {
    grim -o HEADLESS-1 "$OUT_DIR/shots/$1.png"
    echo "e2e: screenshot $1.png"
}

fixture_seconds="$(python3 -c 'import sys, wave; w = wave.open(sys.argv[1]); print(w.getnframes() / w.getframerate())' "$JISUNO_E2E_WAV")"

# --- dictation: hold, screenshot while listening, let the fixture play, release ---
echo "e2e: dictation ($fixture_seconds s fixture)"
"$BIN" ctl dictate-start
sleep 2
if [ "$STREAMING" -eq 1 ]; then
    # The streaming model shows live text: wait for a partial, then shoot.
    wait_for "a live partial while listening" 4 log_has "partial: "
    sleep 0.3
fi
shot 01-listening
# The debug WAV plays in real time, so keep the hold open for the whole
# fixture plus a margin, or the transcript is cut short.
sleep "$(python3 -c 'import sys; print(max(0.0, float(sys.argv[1]) + 1.0 - 2.0))' "$fixture_seconds")"
"$BIN" ctl dictate-stop

wait_for "the first insert" 40 log_has "inserted "
sleep 0.5
shot 02-after-insert
wtype -k Return
wait_for "the dictated text ('$EXPECT') in the terminal" 20 \
    sh -c "grep -q -- '$EXPECT' '$OUT'"
echo "e2e: typed text contains '$EXPECT'"

# --- hands-free: toggle on, pause, screenshot paused, resume, toggle off ---
echo "e2e: hands-free with pause"
inserts_before="$(count_in_log 'inserted ')"
"$BIN" ctl toggle
wait_for "the hands-free session" 10 log_has "hud: hands-free"
sleep 1.5
"$BIN" ctl pause
wait_for "the paused HUD" 10 log_has "hud: hands-free paused"
sleep 0.8
shot 03-paused
"$BIN" ctl pause
wait_for "the resume" 10 log_has "hud: hands-free resumed"
sleep 0.5
"$BIN" ctl toggle
wait_for "the hands-free insert" 40 \
    sh -c "[ \"\$(grep -c -- 'inserted ' '$APP_LOG')\" -gt '$inserts_before' ]"
sleep 0.5
shot 04-after-handsfree

kill -0 "$APP_PID" 2>/dev/null || die "jisuno app exited during the run"
"$BIN" ctl status >/dev/null || die "control socket stopped answering"
