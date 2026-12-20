#!/usr/bin/env bash
# Re-runs the jobs of a CI run that GitHub cancelled because no hosted runner
# picked them up, waits for the re-run, and for core, android or ios on main
# then starts tag-release. Used by .github/workflows/requeue.yml; see
# docs/release.md.
#
# GitHub's macOS arm64 runners are sometimes short: a job that no runner
# takes within about 15 minutes is cancelled with the annotation "The job was
# not acquired by Runner of type hosted even after multiple attempts". Only a
# run whose every job that did not pass ended that way is re-run; a real
# failure is left for a person.
#
# Env: GH_TOKEN, GITHUB_REPOSITORY, RUN_ID; WORKFLOW, EVENT, BRANCH, HEAD_SHA
#      (of the run; read from the API when WORKFLOW is empty, as for a
#      workflow_dispatch with a run id); MAX_ATTEMPTS (default 3: two re-runs);
#      DRY_RUN=1 — only say what would be done (testing).
set -euo pipefail

repo=${GITHUB_REPOSITORY:?}
run=${RUN_ID:?}
[[ "$run" =~ ^[0-9]+$ ]] || { echo "::error::not a run id: $run"; exit 1; }
max=${MAX_ATTEMPTS:-3}

# Jobs of one attempt that neither passed nor were skipped: "<id> <conclusion>".
not_passed() {
  gh api "repos/$repo/actions/runs/$run/attempts/$1/jobs?per_page=100" \
    --jq '.jobs[] | select(.conclusion != null and .conclusion != "success" and .conclusion != "skipped" and .conclusion != "neutral") | "\(.id) \(.conclusion)"'
}

# Whether every job of attempt $1 that did not pass was cancelled for want of
# a runner (and at least one was).
got_no_runner() {
  local jobs id conclusion notes
  jobs=$(not_passed "$1")
  [ -n "$jobs" ] || return 1
  while read -r id conclusion; do
    [ "$conclusion" = cancelled ] || return 1
    notes=$(gh api "repos/$repo/check-runs/$id/annotations" --jq '.[].message')
    grep -q 'not acquired by Runner' <<<"$notes" || return 1
  done <<<"$jobs"
}

act() {
  if [ -n "${DRY_RUN:-}" ]; then echo "would run: $*"; else "$@"; fi
}

# Sourced (tests): only the functions above.
[[ "${BASH_SOURCE[0]}" == "$0" ]] || return 0

# Started by workflow_dispatch with a run id (cli-release, for its cancelled
# macOS build): the run's workflow, event, branch and commit from the API.
if [ -z "${WORKFLOW:-}" ]; then
  IFS=$'\t' read -r WORKFLOW EVENT BRANCH HEAD_SHA < <(
    gh api "repos/$repo/actions/runs/$run" --jq '[.name, .event, .head_branch, .head_sha] | @tsv'
  )
  echo "Run $run: $WORKFLOW ($EVENT) on $BRANCH at ${HEAD_SHA:0:7}"
fi

reran=false
while :; do
  info=$(gh api "repos/$repo/actions/runs/$run" \
    --jq '"\(.status) \(.conclusion // "-") \(.run_attempt)"')
  read -r status conclusion attempt <<<"$info"
  if [ "$status" != completed ]; then
    # Another re-run (by a person, or an earlier requeue) is under way.
    gh run watch "$run" -R "$repo" --interval 60 >/dev/null 2>&1 || sleep 60
    continue
  fi
  if [ "$conclusion" = success ]; then
    echo "Run $run passed (attempt $attempt)"
    break
  fi
  if ! got_no_runner "$attempt"; then
    echo "Run $run attempt $attempt is '$conclusion' for another reason than a missing runner: nothing to re-run"
    exit 0
  fi
  if [ "$attempt" -ge "$max" ]; then
    echo "::warning::Run $run got no runner in $attempt attempts; re-run it by hand (gh run rerun $run --failed)"
    exit 0
  fi
  echo "Run $run attempt $attempt: jobs got no runner; re-running them (attempt $((attempt + 1)) of $max)" |
    tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
  act gh run rerun "$run" -R "$repo" --failed
  reran=true
  [ -z "${DRY_RUN:-}" ] || exit 0
  sleep 30
done

# A re-run started with the workflow token may not start tag-release when it
# finishes (workflow_run), so start it here. With require_ci it tags only a
# version that has no tag yet and only when core, android and ios are all
# green on the commit: harmless if tag-release also ran by itself.
if [ "$reran" = true ] && [ "${BRANCH:-}" = main ] && [ "${EVENT:-}" = push ] &&
  [[ " core android ios " == *" ${WORKFLOW:-} "* ]]; then
  act gh workflow run tag-release.yml -R "$repo" --ref main \
    -f commit="${HEAD_SHA:?}" -f require_ci=true
  echo "Started tag-release for ${HEAD_SHA:0:7}" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
fi
