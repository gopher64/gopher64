#!/usr/bin/env bash
# Runs an RPX in Cemu for N seconds and prints what the app wrote to the console.
#
#   wiiu/cemu-run.sh target/wiiu/gopher64.rpx 60
#
# Cemu 2.6's x64 recompiler (under Rosetta on Apple Silicon) crashes with "signal 10" on lwarx/stwcx.
# loops, which every Rust atomic and Mutex compiles to, so the interpreter is the default. It is slow:
# use it to check behavior, not speed. Set CEMU_FLAGS to override the flags.
set -u
RPX=${1:?usage: cemu-run.sh <rpx> [seconds]}
SECS=${2:-40}
CEMU=${CEMU:-/Applications/Cemu.app/Contents/MacOS/Cemu}
LOG=${CEMU_LOG:-$HOME/Library/Application Support/Cemu/log.txt}
# shellcheck disable=SC2086
"$CEMU" ${CEMU_FLAGS---force-interpreter} -g "$RPX" >/dev/null 2>&1 &
PID=$!
sleep "$SECS"
kill "$PID" 2>/dev/null
sleep 2
sed -n '/------- Run title -------/,$p' "$LOG" | cut -c1-250
