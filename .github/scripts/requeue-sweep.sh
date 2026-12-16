#!/usr/bin/env bash
# The scheduled half of requeue (.github/workflows/requeue.yml; see
# docs/release.md). GitHub sends no workflow_run event for a run that a
# workflow started with its token — cli-release dispatched by tag-release,
# requeue's own re-runs — so this sweep, every 20 minutes:
#
# 1. re-runs recent runs of core, android, ios and cli-release whose every
#    job that did not pass was cancelled for want of a runner (twice at most,
#    like requeue.sh; nothing is waited for);
# 2. when the version on main has no tag yet, starts tag-release with
#    require_ci=true for its bump commit (and for main's head if that is
#    another commit): it tags only when core, android and ios are green.
#
# Env: GH_TOKEN, GITHUB_REPOSITORY; MAX_ATTEMPTS (default 3); HOURS (how far
#      back, default 12); DRY_RUN=1 — only say what would be done.
# shellcheck source-path=SCRIPTDIR
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
repo=${GITHUB_REPOSITORY:?}
max=${MAX_ATTEMPTS:-3}
since=$(date -u -d "-${HOURS:-12} hours" +%Y-%m-%dT%H:%M:%SZ)

# not_passed / got_no_runner use $repo and $run.
run=0
RUN_ID=0 source "$here/requeue.sh"

act() {
  if [ -n "${DRY_RUN:-}" ]; then echo "would run: $*"; else "$@"; fi
}

for wf in core android ios cli-release; do
  runs=$(gh api "repos/$repo/actions/workflows/$wf.yml/runs?status=completed&created=>$since&per_page=30" \
    --jq '.workflow_runs[] | select(.conclusion == "failure" or .conclusion == "cancelled") | "\(.id) \(.run_attempt) \(.head_branch)"')
  while read -r id attempt branch; do
    [ -n "$id" ] || continue
    run=$id
    if [ "$attempt" -lt "$max" ] && got_no_runner "$attempt"; then
      echo "$wf run $id ($branch) attempt $attempt got no runner: re-running it" |
        tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
      # Fails harmlessly if requeue.sh re-ran it a moment ago.
      act gh run rerun "$id" -R "$repo" --failed || true
    fi
  done <<<"$runs"
done

# A version on main without its tag.
head=$(gh api "repos/$repo/commits/main" --jq .sha)
version=$(gh api "repos/$repo/contents/app/pubspec.yaml?ref=$head" --jq .content | base64 -d |
  sed -n 's/^version: *\([0-9][0-9.]*\).*/\1/p')
[ -n "$version" ] || { echo "::warning::no version in app/pubspec.yaml at ${head:0:7}"; exit 0; }
if gh api "repos/$repo/git/ref/tags/v$version" >/dev/null 2>&1; then
  echo "v$version is tagged"
  exit 0
fi
echo "v$version has no tag yet: asking tag-release (it tags only with green CI)" |
  tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
act gh workflow run tag-release.yml -R "$repo" --ref main -f require_ci=true
bump=$(gh api "repos/$repo/commits?sha=$head&path=app/pubspec.yaml&per_page=1" --jq '.[0].sha')
if [ "$bump" != "$head" ]; then
  act gh workflow run tag-release.yml -R "$repo" --ref main -f commit="$head" -f require_ci=true
fi
