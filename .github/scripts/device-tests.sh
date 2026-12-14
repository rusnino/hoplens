#!/usr/bin/env bash
# Runs the device tests (app/integration_test) on one emulator or simulator.
# Retries once when the Dart Development Service fails to start — a CI
# emulator problem that happens before any test runs — and never for a
# failing test. Usage, from app/: device-tests.sh <device id> <bandwidth host>
set -uo pipefail
device="$1"
host="$2"
log="$(mktemp)"

run() {
  flutter test integration_test -d "$device" \
    --dart-define=HOPLENS_LIVE=true --dart-define=HOPLENS_BW_HOST="$host" \
    2>&1 | tee "$log"
  return "${PIPESTATUS[0]}"
}

# The emulator can drop off adb along with the DDS failure: wait until it
# is back and booted before the second run (up to 5 minutes). A simulator
# id is not an adb device, so iOS skips this.
device_back() {
  [[ "$device" == emulator-* ]] || return 0
  adb reconnect offline >/dev/null 2>&1 || true
  for _ in $(seq 60); do
    booted="$(adb -s "$device" shell getprop sys.boot_completed 2>/dev/null | tr -d '\r')"
    [[ "$booted" == 1 ]] && return 0
    sleep 5
  done
  echo "::error::$device did not come back on adb within 5 minutes"
  return 1
}

run && exit 0
if grep -q "Failed to start Dart Development Service" "$log"; then
  echo "::warning::The Dart Development Service did not start; running the device tests once more"
  device_back || exit 1
  run && exit 0
fi
exit 1
