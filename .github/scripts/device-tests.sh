#!/usr/bin/env bash
# Runs the device tests (app/integration_test) on one emulator or simulator.
# Retries once, and never for a failing test, when the run broke before any
# test could report:
# - the Dart Development Service failed to start (a CI emulator problem);
# - the app was built and then nothing came for $DEVICE_TESTS_STALL seconds
#   (default 300): the app never started its tests. Seen on the iOS
#   simulator, silent until the job's 40-minute limit. A normal run prints
#   its first result within a minute of the build and then every few
#   seconds.
# Before the second run the device is brought back: the emulator back on
# adb, the simulator rebooted.
# Usage, from app/: device-tests.sh <device id> <bandwidth host>
set -uo pipefail
device="$1"
host="$2"
stall="${DEVICE_TESTS_STALL:-300}"
log="$(mktemp)"
status="$(mktemp)"
pidfile="$(mktemp)"
stalled=0

# A process and everything it started (flutter starts xcodebuild, simctl,
# adb and the Dart tool).
kill_tree() {
  local child
  for child in $(pgrep -P "$1" 2>/dev/null); do
    kill_tree "$child"
  done
  kill -TERM "$1" 2>/dev/null || true
}

# Until the run ends: stop it when the build is done and the log stays the
# same size for $stall seconds.
watch_run() {
  local pipe=$1 size=0 now last=$SECONDS
  while kill -0 "$pipe" 2>/dev/null; do
    sleep 5
    now=$(wc -c <"$log")
    if ((now != size)); then
      size=$now
      last=$SECONDS
    elif ((SECONDS - last >= stall)) && grep -qE 'Xcode build done|Built build/' "$log"; then
      echo "::warning::Nothing for ${stall}s after the build: the app did not start its tests; stopping this run"
      stalled=1
      kill_tree "$(cat "$pidfile")"
      return
    fi
  done
}

run() {
  : >"$log"
  : >"$status"
  stalled=0
  (
    flutter test integration_test -d "$device" \
      --dart-define=HOPLENS_LIVE=true --dart-define=HOPLENS_BW_HOST="$host" 2>&1 &
    echo "$!" >"$pidfile"
    wait "$!"
    echo "$?" >"$status"
  ) | tee "$log" &
  local pipe=$!
  watch_run "$pipe"
  wait "$pipe"
  ((stalled == 0)) && [[ "$(cat "$status")" == 0 ]]
}

# The emulator can drop off adb along with the DDS failure: wait until it
# is back and booted (up to 5 minutes). A simulator is rebooted.
device_back() {
  if [[ "$device" == emulator-* ]]; then
    adb reconnect offline >/dev/null 2>&1 || true
    for _ in $(seq 60); do
      booted="$(adb -s "$device" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')"
      [[ "$booted" == 1 ]] && return 0
      sleep 5
    done
    echo "::error::$device did not come back on adb within 5 minutes"
    return 1
  fi
  if command -v xcrun >/dev/null; then
    xcrun simctl shutdown "$device" >/dev/null 2>&1 || true
    if ! xcrun simctl bootstatus "$device" -b >/dev/null; then
      echo "::error::the simulator $device did not boot again"
      return 1
    fi
  fi
  return 0
}

run && exit 0
if ((stalled)); then
  echo "::warning::The device tests never started; running them once more"
elif grep -q "Failed to start Dart Development Service" "$log"; then
  echo "::warning::The Dart Development Service did not start; running the device tests once more"
else
  exit 1
fi
device_back || exit 1
run && exit 0
exit 1
