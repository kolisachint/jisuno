#!/usr/bin/env bash
# Run the three-model latency/memory/WER comparison on a Mac (Apple silicon
# by default) and write compare.json and compare.txt.
#
# Usage:
#   scripts/bench-m1.sh [FIXTURES_DIR] [OUT_DIR]
#
# FIXTURES_DIR: name.wav + name.txt pairs (16 kHz mono). Without it, two
#   clips are generated with `say` the same way the CI bench job does.
# OUT_DIR: default ./bench-out. Writes OUT_DIR/compare.json (JSON) and
#   OUT_DIR/compare.txt (the human table).
#
# Models must be installed first (`jisuno setup --model <id>`); the bench
# never downloads. The Nemotron rows need nemotron-speech-streaming-en-0.6b-int8.
# Close other apps and check `uptime` load < 1.5 first: the streaming numbers
# are wall-clock, and the run takes roughly 10 to 15 minutes.
set -euo pipefail

fixtures="${1:-}"
out="${2:-bench-out}"
mkdir -p "$out"

if [ -z "$fixtures" ]; then
  fixtures="$(mktemp -d)/bench-fixtures"
  mkdir -p "$fixtures"
  make_fixture() {
    local name="$1" text="$2"
    say -o "$fixtures/$name.aiff" "$text"
    afconvert -f WAVE -d LEI16@16000 -c 1 "$fixtures/$name.aiff" "$fixtures/$name.wav"
    rm -f "$fixtures/$name.aiff"
    printf '%s\n' "$text" > "$fixtures/$name.txt"
  }
  make_fixture short "The quick brown fox jumps over the lazy dog."
  make_fixture medium "Please send the quarterly report to the finance team before Friday."
fi

echo "fixtures: $fixtures"
echo "load before run: $(uptime)"

cargo run --release -p jisuno-bench -- \
  --compare --fixtures-dir "$fixtures" --runs 3 --warmup 1 --json \
  > "$out/compare.json" 2> "$out/compare.txt"

cat "$out/compare.txt"
echo "wrote $out/compare.json and $out/compare.txt"
