#!/usr/bin/env bash
# Runs a build command; when it fails on a download — Maven Central and the
# Gradle plugin portal answer shared runner IPs with 429 Too Many Requests
# now and then — waits and runs it again, three times in all (after 60 and
# 120 s). Any other failure is final. Flutter's own retry comes after
# 100 ms, too soon for a rate limit.
# Usage: retry-downloads.sh <command> [args…]
set -uo pipefail
log="$(mktemp)"
pause="${RETRY_DOWNLOADS_WAIT:-60}"

# A failure to download, not to build: what Gradle, Flutter and CocoaPods
# print then.
download_failed() {
  grep -qE 'Received status code (429|5[0-9][0-9])|Could not (GET|HEAD) .https?://|while downloading artifacts from the network|Read timed out|Connection reset|Could not download' "$1"
}

for attempt in 1 2 3; do
  "$@" 2>&1 | tee "$log"
  status=${PIPESTATUS[0]}
  ((status == 0)) && exit 0
  download_failed "$log" || exit "$status"
  ((attempt == 3)) && break
  wait=$((pause * attempt))
  echo "::warning::A download failed (attempt $attempt of 3); trying again in ${wait}s"
  sleep "$wait"
done
echo "::error::Downloads kept failing; re-run the job later"
exit 1
