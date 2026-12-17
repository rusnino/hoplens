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

gh repo view "$repo" --json description,repositoryTopics,hasWikiEnabled,hasProjectsEnabled,deleteBranchOnMerge
