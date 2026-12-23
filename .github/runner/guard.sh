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

# Does main contain the commit? Git fetches main's commits — no trees, no
# files (--filter=tree:0), some hundreds of kB — into a new directory and
# asks whether the commit is main or one of its ancestors. Git over HTTPS
# has no limit like the REST API's 60 requests an hour without a token: the
# compare API this replaced answered 403 to the Mac on 2026-12-23. No git
# config of the runner's user is read, and objects missing from main are not
# fetched on demand. A commit main does not have, or no answer from GitHub
# after three tries, is refused.
unset GIT_DIR GIT_WORK_TREE GIT_COMMON_DIR GIT_OBJECT_DIRECTORY GIT_ALTERNATE_OBJECT_DIRECTORIES
export GIT_CONFIG_NOSYSTEM=1 GIT_CONFIG_GLOBAL=/dev/null GIT_NO_LAZY_FETCH=1 GIT_TERMINAL_PROMPT=0
git=/usr/bin/git
tmp=$(mktemp -d) || refuse "no temporary directory"
trap 'rm -rf "$tmp"' EXIT
"$git" init -q --bare "$tmp/main.git" 2>/dev/null || refuse "git does not run"
fetched=
for try in 1 2 3; do
  if "$git" -C "$tmp/main.git" -c http.lowSpeedLimit=1000 -c http.lowSpeedTime=20 \
    fetch -q --no-tags --filter=tree:0 "https://github.com/$repo.git" main 2>/dev/null; then
    fetched=1
    break
  fi
  [ "$try" = 3 ] || sleep 5
done
[ -n "$fetched" ] || refuse "GitHub did not give main's commits, so whether main contains ${sha:0:7} is not known"

if "$git" -C "$tmp/main.git" merge-base --is-ancestor "$sha" FETCH_HEAD 2>/dev/null; then
  echo "Guard: ${sha:0:7} is on main ($GITHUB_EVENT_NAME, $GITHUB_REF): allowed."
else
  refuse "main does not contain ${sha:0:7}"
fi
