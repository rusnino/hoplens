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

run && exit 0
if grep -q "Failed to start Dart Development Service" "$log"; then
  echo "::warning::The Dart Development Service did not start; running the device tests once more"
  run && exit 0
fi
exit 1
