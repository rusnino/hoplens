# Self-hosted Mac runner

GitHub's macOS arm64 runners run short: on 2026-12-17 v0.61.1 waited over
three hours for one ([release.md](release.md)). A Mac of the owner's can
take the macOS jobs of `main` and of release tags; pull requests stay on
GitHub's runners. It is off until the repository variable `MAC_RUNNER` is
`self`.

## What runs there

| Workflow | Job | When | On GitHub's runner (Dec 2026) |
|---|---|---|---|
| `core` | Rust core (macos-latest) | a push to `main` | 1–5 min |
| `ios` | build (unsigned) | a push to `main` | 13–16 min |
| `ios` | Device tests (iOS simulator) | a push to `main` | 13–21 min |
| `ios` | Device tests (iOS simulator, iPad) | a push to `main` | — (only here) |
| `cli-release` | Build (macos) | a `v*` tag | 3–4 min |

Each job's `runs-on` sends it to the runner labelled `hoplens` when
`vars.MAC_RUNNER == 'self'` and the ref is `main` (or a `v*` tag), and to
`macos-latest` otherwise. One runner takes one job at a time, so the jobs of
a merge queue there. When the Mac sleeps, they wait in GitHub's queue (up to
a day) — before a trip, switch back:

```bash
gh variable set MAC_RUNNER --body self   -R rusnino/hoplens   # the Mac
gh variable set MAC_RUNNER --body github -R rusnino/hoplens   # GitHub's runners
```

## Who can run code there

The repository is public, so this is the part that matters:

1. **Routing.** The workflows send only `main` and `v*` tags to the Mac, never
   a pull request.
2. **The guard** ([`.github/runner/guard.sh`](../.github/runner/guard.sh)),
   root's and outside the runner, runs before every job
   (`ACTIONS_RUNNER_HOOK_JOB_STARTED`). It lets a job start only for this
   repository, a `push` or `workflow_dispatch`, the ref `main` or `v*`, and a
   commit that `main` contains (git fetches `main`'s commits only, no files,
   into a new directory and checks the commit is `main` or an ancestor; since
   2026-12-23, when GitHub's compare API, limited to 60 requests an hour
   without a token, answered 403). Anything else — a pull request that edits
   a workflow to ask for this runner, a tag on a commit that is not on
   `main`, no answer from GitHub after three tries — fails before its first
   step.
3. **`main` changes only by merging a pull request.** The `main protected`
   ruleset requires a pull request for every change (no approval: the owner
   cannot approve his own) and refuses deleting and force-pushing `main`,
   with no bypass: no one pushes to `main` directly, the owner included. The
   ordinary Merge button works, the GitHub mobile app's too. Merging takes
   write access, which only the owner has: no collaborator, and Dependabot
   and a fork's pull request cannot merge (a fork's workflows wait for the
   owner's approval). `v*` tags can be created (tag-release) but not moved
   or deleted. The workflow token reads only unless a workflow asks for
   more — so a workflow of a branch in this repository, which only the
   owner (and agent sessions as him) can push, could ask for write and
   merge; that is the same trust as the owner's own branches. All of it is
   in [`.github/scripts/repo-settings.sh`](../.github/scripts/repo-settings.sh).
   Until 2026-12-20 the rule was "restrict updates" with an admin bypass through
   pull requests, which made every merge a "bypass rules" merge — a tick box
   that the GitHub mobile app does not offer.
4. **Agent sessions** act on GitHub as the owner (the API sees `rusnino`),
   so no setting can tell them apart: the ruleset stops their direct pushes
   to `main` as it stops his, and [CLAUDE.md](../CLAUDE.md) forbids them to
   merge (which the ruleset cannot stop, for him or them), push to `main`,
   touch tags or change settings.
5. **A separate macOS user.** The runner runs as a standard user
   (`hoplens-ci`), not an administrator, with the owner's home closed to it
   (`chmod 700`), its own keychain and simulators. The jobs that run there use
   no secrets: signing, store uploads and the Homebrew and Scoop tokens stay
   on GitHub's runners.

What this does not cover: the code on `main` and what it pulls in (crates,
pub packages, actions) runs with that user's rights and network, the local
network included — the same trust as building the project on the Mac by
hand.

## What it takes

Estimates for this project, not measurements on the owner's Mac:

- **A Mac with Apple silicon** and the current Xcode.
- **Disk.** Xcode (about 12 GB) and the iOS simulator runtime (about 8 GB)
  are shared by all users. In the runner's home: Flutter (about 3 GB), the
  Rust toolchain with the Mac and iOS targets (about 2 GB), caches and build
  directories (10–15 GB). About 45 GB free without Xcode installed yet,
  25–30 GB with it.
- **Memory.** 16 GB is comfortable: an Xcode build or a booted simulator
  next to the owner's own work, plus about 1 GB for the second logged-in
  user. 8 GB works and swaps.
- **Time.** GitHub's runner (3 cores of an M1, 7 GB) spends 35–40 minutes on
  the jobs of one merge. An 8-core Mac with warm caches should need roughly
  half, in a row on one runner; a fanless MacBook Air slows down in a long
  build, and the first run downloads everything.
- **The runner's session on screen for the simulators.** A simulator draws
  through the GPU, which macOS seems to give only to the session on screen:
  with `hoplens-ci` switched to the background (fast user switching) the
  simulator boots but starts no app — `backboardd` logs
  `IOSurfaceQueryTransactionList got non-success return from kernel` and the
  screen stays at the Apple logo; with its session in front the same iPhone
  passed (2026-12-21). Builds, `core` and the CLI do not need it. So leave
  the Mac on `hoplens-ci`'s session when it is not in use (whether a locked
  screen is enough is not checked yet),
  or switch to it before merging: the iOS device jobs check it first and,
  if another session is on screen, fail at once with what to do — switch to
  `hoplens-ci`, then **Re-run failed jobs** (a release waits for the
  iPhone's).
- **Flutter from the tool cache.** The SDK stays in the runner's tool cache
  (`_work/_tool/flutter`) between jobs, so the iOS jobs restore GitHub's
  2 GB Flutter cache only on GitHub's runners: on the Mac the download
  crawled for up to 12 minutes and then timed out.
- **Awake, online and on power** when merging. A MacBook sleeps with the lid
  closed (unless it runs closed with a display);
  `sudo pmset -c sleep 0` keeps it awake on the charger.

## Setting it up

`setup-mac.sh` and `guard.sh` are fetched from `main` below.

**1. As the owner (an administrator), in Terminal:**

```bash
# A standard user for the runner; asks for its password.
sudo sysadminctl -addUser hoplens-ci -fullName "HopLens CI" -password -
# Close the owner's home to other users; ls -ld ~ then shows drwx------.
chmod 700 ~
# Xcode (App Store or developer.apple.com) for every user, and the iOS
# simulator runtime.
sudo xcode-select -s /Applications/Xcode.app
sudo xcodebuild -license accept
sudo xcodebuild -runFirstLaunch
xcodebuild -downloadPlatform iOS
# CocoaPods for the iOS builds (the Rust bridge is a CocoaPods plugin;
# GitHub's macOS images have it). Homebrew's /opt/homebrew/bin is on the
# jobs' PATH.
brew install cocoapods
# The guard, root's.
curl -fsSLO https://raw.githubusercontent.com/rusnino/hoplens/main/.github/runner/guard.sh
sudo mkdir -p /usr/local/libexec
sudo install -o root -g wheel -m 755 guard.sh /usr/local/libexec/hoplens-runner-guard.sh
# The repository's settings (rulesets, fork approval, read-only token), from a
# checkout of the repository.
bash .github/scripts/repo-settings.sh
# A registration token for step 2, valid for an hour.
gh api -X POST repos/rusnino/hoplens/actions/runners/registration-token --jq .token
```

**2. As `hoplens-ci`:** switch to it (fast user switching: the menu bar's user
menu, or Control Centre), open Terminal:

```bash
curl -fsSLO https://raw.githubusercontent.com/rusnino/hoplens/main/.github/runner/setup-mac.sh
bash setup-mac.sh
```

It refuses to run as an administrator or without the guard, checks Xcode,
the simulator runtime (and gives this user an iPhone simulator) and
CocoaPods, installs
rustup and iperf3 (the bandwidth device tests' server) in this home,
downloads the newest runner and checks its SHA-256 against the release
notes, registers it with the label `hoplens` and the guard, and starts it as
this user's LaunchAgent. Switch back to your own account without logging
`hoplens-ci` out: the runner runs while that user is logged in, so after a
restart log it in again.

**3. Switch it on and try it:**

```bash
gh variable set MAC_RUNNER --body self -R rusnino/hoplens
gh workflow run core -R rusnino/hoplens --ref main
```

The job "Rust core (macos-latest)" should name the runner `hoplens-…`, and
its "Set up runner" step shows `Guard: … is on main`.

## Taking it away

```bash
gh variable set MAC_RUNNER --body github -R rusnino/hoplens
```

Then as `hoplens-ci`: `cd ~/actions-runner && ./svc.sh uninstall`, and
`./config.sh remove --token …` with the command that Settings → Actions →
Runners → the runner → Remove shows; as the owner `sudo sysadminctl
-deleteUser hoplens-ci` and `sudo rm /usr/local/libexec/hoplens-runner-guard.sh`.
