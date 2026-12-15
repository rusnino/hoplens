#!/usr/bin/env bash
# Tags the commit that set a version and publishes its GitHub Release with the
# notes from docs/releases/vX.Y.Z.md. Used by the tag-release workflow;
# see docs/release.md.
#
#   tag-release.sh [COMMIT]   COMMIT defaults to the commit that last changed
#                             the version line of app/pubspec.yaml on HEAD.
# Env: GH_TOKEN, GITHUB_REPOSITORY; PRERELEASE=true|false (default true);
#      REQUIRE_CI=1 — automatic mode: COMMIT is the commit CI just ran on; it
#      is tagged only if its version has no tag yet and core, android and ios
#      are all green on it. So a version is tagged at its first green commit
#      (normally the bump; a later fix if the bump was red).
set -euo pipefail

repo=${GITHUB_REPOSITORY:?}
version_at() {
  git show "$1:app/pubspec.yaml" | sed -n 's/^version: *\([0-9][0-9.]*\).*/\1/p'
}

if [ -n "${1:-}" ]; then
  commit=$(git rev-parse --verify "$1^{commit}")
else
  # The bump commit, not HEAD: later commits may only touch docs.
  commit=$(git log -1 --format=%H -G '^version: ' HEAD -- app/pubspec.yaml)
fi
version=$(version_at "$commit")
[ -n "$version" ] || { echo "::error::no version in app/pubspec.yaml at $commit"; exit 1; }
tag="v$version"

if git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
  if [ -n "${REQUIRE_CI:-}" ]; then
    echo "$tag already tagged; nothing to do"; exit 0
  fi
  if [ "$(git rev-parse "$tag^{commit}")" != "$commit" ]; then
    echo "::error::$tag already points to another commit"; exit 1
  fi
fi

if [ -n "${REQUIRE_CI:-}" ]; then
  for wf in core android ios; do
    conclusion=$(gh api "repos/$repo/actions/runs?head_sha=$commit&per_page=100" \
      --jq "[.workflow_runs[] | select(.name == \"$wf\")] | sort_by(.created_at) | last | .conclusion // \"missing\"")
    if [ "$conclusion" != success ]; then
      echo "$wf on ${commit:0:7} is '$conclusion'; waiting for green CI before tagging $tag"
      exit 0
    fi
  done
fi

notes="docs/releases/$tag.md" # from the checked-out branch, not the old commit
[ -f "$notes" ] || { echo "::error::$notes is missing — write the release notes"; exit 1; }

git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
if ! git rev-parse -q --verify "refs/tags/$tag" >/dev/null; then
  git tag -a "$tag" "$commit" -m "HopLens $version"
  if ! out=$(git push origin "$tag" 2>&1); then
    echo "$out"
    if grep -q "without .workflows. permission" <<<"$out"; then
      # GITHUB_TOKEN may not create a ref whose workflow files exist on no
      # branch (an older commit whose .github/workflows/ has since changed).
      echo "::error::GitHub does not let the workflow token tag ${commit:0:7}: its .github/workflows differ from every branch. Push the tag yourself — git tag -a $tag ${commit:0:7} -m \"HopLens $version\" && git push origin $tag — then re-run this workflow."
    fi
    exit 1
  fi
fi

body=$(cat "$notes")
prev=$(git describe --tags --abbrev=0 --match 'v*' "$tag^" 2>/dev/null || true)
if [ -n "$prev" ]; then
  body+=$'\n\n'"**Full changelog:** https://github.com/$repo/compare/$prev...$tag"
fi
newest=$(git tag -l 'v*' --sort=-v:refname | head -1)
latest=$([ "$newest" = "$tag" ] && echo true || echo false)
pre=$([ "${PRERELEASE:-true}" = true ] && echo --prerelease || echo --prerelease=false)

new_release=false
if gh release view "$tag" >/dev/null 2>&1; then
  gh release edit "$tag" --title "HopLens $version" --notes "$body" "$pre" --latest="$latest"
else
  gh release create "$tag" --verify-tag --title "HopLens $version" --notes "$body" "$pre" --latest="$latest"
  new_release=true
fi
echo "Released $tag at ${commit:0:7}" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"

# A tag pushed with the workflow token starts no workflow, but a dispatch
# does: build the command-line tool (cli-release.yml attaches its archives
# and updates the Homebrew formula; it needs no signing key) and the signed
# APK (release.yml attaches it). Without the upload key the APK build would
# be debug-signed and attach nothing.
if [ "$new_release" = true ]; then
  gh workflow run cli-release.yml --ref "$tag"
  echo "Started the CLI release build for $tag" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
  if [ "${HAS_UPLOAD_KEY:-false}" = true ]; then
    gh workflow run release.yml --ref "$tag"
    echo "Started the release build for $tag" | tee -a "${GITHUB_STEP_SUMMARY:-/dev/null}"
  else
    echo "::notice::No upload key in the secrets: no release build for $tag (docs/release.md)"
  fi
fi
