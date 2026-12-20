#!/usr/bin/env bash
# The repository's settings on GitHub: About (description, topics), the tabs
# it uses, and security features. Agent sessions cannot change repository
# settings, so the owner runs this once with his own `gh` login:
#
#   bash .github/scripts/repo-settings.sh
#
# Safe to run again. The social preview (docs/social-preview.png) has no API:
# Settings › General › Social preview › Edit › Upload an image.
set -euo pipefail
repo=rusnino/hoplens

gh repo edit "$repo" \
  --description "Open-source network diagnostics for iOS and Android: ping, traceroute (Paris, every ECMP path), path MTU, path monitoring, LAN and port scans, DNS / WHOIS / ASN, iperf3 and xfr bandwidth tests. Flutter UI on a Rust core, plus the hoplens CLI for macOS, Linux and Windows with a network doctor, a TLS check and MCP tools for AI agents." \
  --remove-topic networking,asn \
  --add-topic network-diagnostics,traceroute,paris-traceroute,mtr,ping,path-mtu-discovery,network-monitoring,port-scanner,lan-scanner,iperf3,dns,whois,tls,mcp-server,cli,flutter,rust,flutter-rust-bridge,ios,android \
  --enable-wiki=false \
  --enable-projects=false \
  --delete-branch-on-merge \
  --enable-secret-scanning \
  --enable-secret-scanning-push-protection

# "Report a vulnerability" on the Security tab (SECURITY.md points there).
gh api -X PUT "repos/$repo/private-vulnerability-reporting" >/dev/null

# main changes only by merging a pull request: the "pull_request" rule (no
# approval needed — the owner cannot approve his own) refuses every direct
# push, the owner's and agent sessions' acting as him included, and leaves
# the ordinary Merge button, the GitHub mobile app's too. Who can merge is
# whoever has write access: the owner (agent sessions act as him, and
# CLAUDE.md forbids them to merge). Dependabot cannot, a fork's pull request
# cannot (its workflows wait for approval and get a read-only token), nor can
# a collaborator, as there is none. No bypass: a bypass list would only bring
# back the "bypass rules" tick box, which the mobile app does not show (with
# the "update" rule every merge needed it). Deleting and force-pushing main
# are refused too. The self-hosted Mac runs only code that main contains
# (docs/self-hosted-runner.md), so this is what keeps it to his code.
ruleset() { # name, target, ref pattern, rules, bypass actors
  local body id
  body=$(cat <<JSON
{
  "name": "$1",
  "target": "$2",
  "enforcement": "active",
  "conditions": { "ref_name": { "include": ["$3"], "exclude": [] } },
  "rules": $4,
  "bypass_actors": $5
}
JSON
)
  id=$(gh api "repos/$repo/rulesets" --jq ".[] | select(.name == \"$1\") | .id")
  if [ -n "$id" ]; then
    gh api -X PUT "repos/$repo/rulesets/$id" --input - <<<"$body" >/dev/null
  else
    gh api -X POST "repos/$repo/rulesets" --input - <<<"$body" >/dev/null
  fi
}
ruleset "main protected" branch "~DEFAULT_BRANCH" '[
    { "type": "deletion" },
    { "type": "non_fast_forward" },
    { "type": "pull_request", "parameters": {
        "required_approving_review_count": 0,
        "dismiss_stale_reviews_on_push": false,
        "require_code_owner_review": false,
        "require_last_push_approval": false,
        "required_review_thread_resolution": false } }
  ]' "[]"
# Tags stay creatable (tag-release creates them with the workflow token) but
# no one moves or deletes them: the "update" rule, with no bypass (GitHub
# takes the "pull_request" bypass for branch rulesets only, and a tag has no
# pull request). To remove a tag, the owner switches the ruleset off for a
# moment in Settings › Rules › Rulesets.
ruleset "release tags" tag "refs/tags/v*" '[
    { "type": "deletion" },
    { "type": "non_fast_forward" },
    { "type": "update", "parameters": { "update_allows_fetch_and_merge": false } }
  ]' "[]"

# Workflows of a pull request from a fork wait for the owner's approval, and
# a workflow's token reads only unless the workflow asks for more (every
# workflow here says what it needs).
gh api -X PUT "repos/$repo/actions/permissions/fork-pr-contributor-approval" \
  -f approval_policy=all_external_contributors
gh api -X PUT "repos/$repo/actions/permissions/workflow" \
  -f default_workflow_permissions=read -F can_approve_pull_request_reviews=false

gh repo view "$repo" --json description,repositoryTopics,hasWikiEnabled,hasProjectsEnabled,deleteBranchOnMerge
gh api "repos/$repo/rulesets" --jq '.[] | "ruleset: \(.name) (\(.target)) \(.enforcement)"'
gh api "repos/$repo/actions/permissions/fork-pr-contributor-approval" --jq '"fork pull requests: approval for \(.approval_policy)"'
gh api "repos/$repo/actions/permissions/workflow" --jq '"workflow token: \(.default_workflow_permissions)"'
