#!/bin/bash
# Sets up the HopLens self-hosted runner on a Mac, for the macOS user that
# runs it: a separate standard (non-admin) user such as hoplens-ci, logged in
# (fast user switching), never the owner's own account.
# docs/self-hosted-runner.md has the whole procedure; the steps that need an
# administrator (the user, Xcode, the guard) come before this one.
#
#   bash setup-mac.sh          # asks for the runner registration token
#
# It checks what an administrator installs (Xcode, the iOS runtime,
# CocoaPods, the guard) and installs into this user's home only: rustup,
# iperf3 (for the bandwidth device tests), the GitHub Actions runner
# (checksum checked) registered to rusnino/hoplens with the label
# "hoplens", and the runner's LaunchAgent.
# Safe to run again; a new token re-registers the runner (--replace).
set -euo pipefail

repo=rusnino/hoplens
guard=/usr/local/libexec/hoplens-runner-guard.sh
iperf_version=3.22.1
runner_dir="$HOME/actions-runner"

say() { printf '\n== %s\n' "$*"; }
die() { printf 'setup-mac.sh: %s\n' "$*" >&2; exit 1; }

say "Checks"
[ "$(uname -sm)" = "Darwin arm64" ] || die "an Apple silicon Mac is needed (this is $(uname -sm))"
[ "$(id -u)" -ne 0 ] || die "run it as the runner's user, not root"
# The runner is a LaunchAgent of this user's desktop session: launchctl can
# load it only from that session (Aqua), not from su, sudo -u or ssh.
session=$(launchctl managername 2>/dev/null || true)
[ "$session" = Aqua ] ||
  die "run it in $(id -un)'s own desktop session (fast user switching, then Terminal there), not through su, sudo or ssh (this is launchctl's \"${session:-?}\" session)"
if dseditgroup -o checkmember -m "$(id -un)" admin >/dev/null 2>&1; then
  die "$(id -un) is an administrator: the runner belongs to a standard user (docs/self-hosted-runner.md)"
fi
[ -x "$guard" ] && [ "$(stat -f %Su "$guard")" = root ] ||
  die "the guard is missing or not root's: an administrator installs it first — sudo install -o root -g wheel -m 755 guard.sh $guard"
developer=$(xcode-select -p 2>/dev/null) || die "no Xcode: an administrator installs it first"
case "$developer" in
  *Xcode*.app/*) ;;
  *) die "xcode-select points at $developer, not Xcode: sudo xcode-select -s /Applications/Xcode.app" ;;
esac
# sed, not head: head exits after the first line, and a later line then
# kills xcodebuild with SIGPIPE, which pipefail and -e turn into a silent stop.
xcodebuild -version | sed -n 1p
# flutter build ios needs CocoaPods (the Rust bridge is a CocoaPods plugin);
# without it the iOS jobs fail with "CocoaPods not installed". Homebrew's,
# installed by an administrator, on the jobs' PATH (.path below).
(PATH="/opt/homebrew/bin:/usr/local/bin:$PATH" && command -v pod >/dev/null) ||
  die "no CocoaPods: an administrator runs brew install cocoapods"
runtime=$(xcrun simctl list runtimes available -j | /usr/bin/python3 -c '
import json, sys
ios = [r for r in json.load(sys.stdin)["runtimes"] if r["platform"] == "iOS"]
print(ios[-1]["identifier"] if ios else "")')
[ -n "$runtime" ] || die "no iOS simulator runtime: an administrator runs xcodebuild -downloadPlatform iOS"
echo "iOS runtime: $runtime"
# Simulators belong to each user; the device tests take the first iPhone of
# the newest runtime.
if ! xcrun simctl list devices available -j | /usr/bin/python3 -c '
import json, sys
devices = json.load(sys.stdin)["devices"].get(sys.argv[1], [])
sys.exit(0 if any(d["name"].startswith("iPhone") for d in devices) else 1)' "$runtime"; then
  type=$(xcrun simctl list devicetypes -j | /usr/bin/python3 -c '
import json, sys
phones = [t["identifier"] for t in json.load(sys.stdin)["devicetypes"] if t["name"].startswith("iPhone")]
print(phones[-1])')
  xcrun simctl create "iPhone (HopLens CI)" "$type" "$runtime"
fi

say "Rust (rustup; the workflows install the pinned toolchain)"
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$PATH"
if ! command -v rustup >/dev/null; then
  tmp=$(mktemp -d)
  base=https://static.rust-lang.org/rustup/dist/aarch64-apple-darwin
  curl -fsSL -o "$tmp/rustup-init" "$base/rustup-init"
  curl -fsSL -o "$tmp/rustup-init.sha256" "$base/rustup-init.sha256"
  (cd "$tmp" && shasum -a 256 -c <(awk '{print $1 "  rustup-init"}' rustup-init.sha256))
  chmod +x "$tmp/rustup-init"
  "$tmp/rustup-init" -y --profile minimal --default-toolchain none --no-modify-path
  rm -rf "$tmp"
fi
rustup --version

say "iperf3 $iperf_version (the bandwidth device tests' server)"
if [[ "$("$HOME/.local/bin/iperf3" --version 2>/dev/null)" != *"iperf $iperf_version"* ]]; then
  tmp=$(mktemp -d)
  # ESnet's tarball and its checksum, both over HTTPS from ESnet.
  base=https://downloads.es.net/pub/iperf
  curl -fsSL -o "$tmp/iperf.tar.gz" "$base/iperf-$iperf_version.tar.gz"
  curl -fsSL -o "$tmp/iperf.sha256" "$base/iperf-$iperf_version.tar.gz.sha256"
  (cd "$tmp" && shasum -a 256 -c <(awk '{print $1 "  iperf.tar.gz"}' iperf.sha256))
  tar -xzf "$tmp/iperf.tar.gz" -C "$tmp"
  # Without OpenSSL (only iperf3's optional authentication needs it).
  (cd "$tmp/iperf-$iperf_version" && ./configure --quiet --prefix="$HOME/.local" --without-openssl &&
    make -s -j "$(sysctl -n hw.ncpu)" && make -s install)
  rm -rf "$tmp"
fi
iperf3 --version | sed -n 1p

say "GitHub Actions runner"
release=$(curl -fsSL -H "Accept: application/vnd.github+json" https://api.github.com/repos/actions/runner/releases/latest)
# The SHA-256 from the release notes (where it sits between HTML comments:
# "name <!-- BEGIN SHA osx-arm64 -->…<!-- END SHA osx-arm64 -->") and the
# asset's digest; both must agree when both are there.
read -r version sha < <(/usr/bin/python3 -c '
import json, re, sys
r = json.load(sys.stdin)
v = r["tag_name"].lstrip("v")
name = "actions-runner-osx-arm64-" + v + ".tar.gz"
m = re.search(re.escape(name) + r"\s*(?:<!--[^>]*-->\s*)?([0-9a-f]{64})", r.get("body") or "")
notes = m.group(1) if m else ""
digest = next((a.get("digest") or "" for a in r.get("assets", []) if a["name"] == name), "")
digest = digest[len("sha256:"):] if digest.startswith("sha256:") else ""
if notes and digest and notes != digest:
    sys.exit("setup-mac.sh: the runner " + v + ": release notes and asset digest disagree")
print(v, notes or digest)' <<<"$release")
[ -n "$sha" ] || die "no checksum for the runner ${version:-?} (release notes or asset digest)"
mkdir -p "$runner_dir"
cd "$runner_dir"
if [ ! -x ./config.sh ] || [ "$(cat .hoplens-version 2>/dev/null)" != "$version" ]; then
  # A runner already configured updates itself; this is the first install.
  # About 90 MB: show the progress, or the script looks stuck here.
  echo "Downloading the runner $version…"
  curl -fL --progress-bar -o runner.tar.gz \
    "https://github.com/actions/runner/releases/download/v$version/actions-runner-osx-arm64-$version.tar.gz"
  echo "$sha  runner.tar.gz" | shasum -a 256 -c
  tar -xzf runner.tar.gz && rm runner.tar.gz
  echo "$version" >.hoplens-version
fi

if [ -f .runner ]; then
  # Registered before: drop the local registration, --replace takes over the
  # runner of the same name on GitHub.
  ./svc.sh stop >/dev/null 2>&1 || true
  ./svc.sh uninstall >/dev/null 2>&1 || true
  rm -f .runner .credentials .credentials_rsaparams
fi
token=${RUNNER_TOKEN:-}
if [ -z "$token" ]; then
  echo "A registration token (valid for an hour): on the owner's account,"
  echo "  gh api -X POST repos/$repo/actions/runners/registration-token --jq .token"
  echo "or Settings → Actions → Runners → New self-hosted runner."
  read -rsp "Token: " token
  echo
fi
[ -n "$token" ] || die "no token"
./config.sh --unattended --replace \
  --url "https://github.com/$repo" --token "$token" \
  --name "hoplens-$(scutil --get LocalHostName)" --labels hoplens --work _work

# The guard before every job, next to what config.sh wrote in .env.
{
  grep -v '^ACTIONS_RUNNER_HOOK_JOB_STARTED=' .env 2>/dev/null || true
  echo "ACTIONS_RUNNER_HOOK_JOB_STARTED=$guard"
} >.env.new
mv .env.new .env
# The jobs' PATH: this user's rustup and iperf3, Homebrew's tools (read
# only: this user may not install there) and the system's. Not this shell's
# PATH, which can carry another user's directories.
echo "$HOME/.cargo/bin:$HOME/.local/bin:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin" >.path

./svc.sh install
./svc.sh start || true
if ! grep -q '^Started:' <<<"$(./svc.sh status)"; then
  die "the runner is registered but did not start. In this session: cd ~/actions-runner && ./svc.sh start; if launchctl says \"Input/output error\", allow it in System Settings › General › Login Items & Extensions (Allow in the Background) and look at ~/Library/Logs/actions.runner.*"
fi
say "Done: the runner runs while $(id -un) is logged in. Switch it on with"
echo "  gh variable set MAC_RUNNER --body self -R $repo"
