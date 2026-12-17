#!/bin/bash
# The HopLens self-hosted runner's guard (docs/self-hosted-runner.md). The
# runner runs it before every job (ACTIONS_RUNNER_HOOK_JOB_STARTED in its
# .env); a non-zero exit fails the job before any of its steps runs.
#
# A job runs on this Mac only for code that is already on main: a push to
# main, a v* tag, or a workflow started by hand or by tag-release, at a
# commit that main contains. main changes only through merges by its owner
# (the "main protected" ruleset, .github/scripts/repo-settings.sh), so a pull
# request — from a fork, from Dependabot or from an agent's branch — cannot
# run code here even if it edits a workflow to ask for this runner.
#
# An administrator installs this file as root's
# (/usr/local/libexec/hoplens-runner-guard.sh), outside the runner's directory
# and the checkout, so the runner's user cannot change it. Its output is in
# the public log ("Set up runner"): it prints nothing but the decision.
set -uo pipefail

repo=rusnino/hoplens

refuse() {
  echo "::error::This self-hosted runner refuses the job: $*. Only code already on main runs here (docs/self-hosted-runner.md)."
  exit 1
}

[ "${GITHUB_REPOSITORY:-}" = "$repo" ] || refuse "repository ${GITHUB_REPOSITORY:-unknown}"

case "${GITHUB_EVENT_NAME:-}" in
  push | workflow_dispatch) ;;
  *) refuse "event ${GITHUB_EVENT_NAME:-unknown} (only push and workflow_dispatch)" ;;
esac

case "${GITHUB_REF:-}" in
  refs/heads/main | refs/tags/v*) ;;
  *) refuse "ref ${GITHUB_REF:-unknown} (only main and v* tags)" ;;
esac

sha=${GITHUB_SHA:-}
[[ "$sha" =~ ^[0-9a-f]{40}$ ]] || refuse "commit ${sha:-unknown}"

# GitHub's compare of the commit with main: "ahead" means main has the
# commit and more, "identical" that it is main. A tag on a commit that main
# does not contain ("behind", "diverged") is refused. Without an answer the
# job is refused too.
status=$(curl -fsS --max-time 20 \
  -H "Accept: application/vnd.github+json" \
  "https://api.github.com/repos/$repo/compare/$sha...main" |
  /usr/bin/python3 -c 'import json, sys; print(json.load(sys.stdin)["status"])' 2>/dev/null) ||
  refuse "GitHub did not say whether main contains ${sha:0:7}"

case "$status" in
  ahead | identical) echo "Guard: ${sha:0:7} is on main ($GITHUB_EVENT_NAME, $GITHUB_REF): allowed." ;;
  *) refuse "main does not contain ${sha:0:7} ($status)" ;;
esac
