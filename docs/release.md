# Releasing HopLens

## Versions

`app/pubspec.yaml` holds the version name (`0.1.0`). The build number
(Android `versionCode`, iOS build) is the GitHub Actions run number of the
`release` workflow, so it only goes up. A `v0.1.1` tag overrides the name.

Every version gets an annotated tag `vX.Y.Z` on the commit that bumps it and
a GitHub Release with the notes from `docs/releases/vX.Y.Z.md` (what changed,
known limits) plus a compare link to the previous tag. Releases stay
pre-release until a build has been tested on a physical phone.

This is automatic. The `tag-release` workflow
(`.github/scripts/tag-release.sh`) runs after `core`, `android` or `ios`
finishes on `main`. If the version in `app/pubspec.yaml` at that commit has no
tag yet and all three are green on it, it tags that commit and publishes the
release as pre-release — normally the bump commit, or the first fix after it
if the bump was red. So a version bump needs, in the same commit, the notes
file `docs/releases/vX.Y.Z.md`; without it the run fails with "…is missing" —
add the notes and the next green run (or `tag-release` by hand) publishes.

By hand (Actions → tag-release → Run workflow, or):

```bash
gh workflow run tag-release -R rusnino/hoplens                    # current version
gh workflow run tag-release -R rusnino/hoplens -f commit=<sha>    # another one
gh workflow run tag-release -R rusnino/hoplens -f prerelease=false
gh workflow run tag-release -R rusnino/hoplens -f commit=<sha> -f require_ci=true  # as if CI just finished on <sha>
```

Re-running for an existing tag only refreshes the notes and flags. A tag
pushed by a workflow does not start other workflows, but a dispatch does:
when it publishes a new release, `tag-release` starts the `cli-release`
build for the tag (the command-line tool, below) and, when the upload key is
in the secrets, the `release` build, which attaches the signed APK. Without
the key it skips that build (a notice in the run says so). To build by hand: `gh workflow run release -R rusnino/hoplens --ref vX.Y.Z`.

The workflow token (`GITHUB_TOKEN`) cannot create a tag on a commit whose
`.github/workflows/` files exist on no branch any more — an older commit,
before a workflow file changed. GitHub rejects that push ("refusing to allow a
GitHub App to create or update workflow … without `workflows` permission"),
and the token can never get that permission. New versions are tagged at a
recent commit, so this only bites when tagging an old one; then push the tag
yourself and re-run — the workflow keeps an existing tag and only publishes
the release.

v0.1.0–v0.4.0 predate this: their tags were pushed by hand and their releases
published by a one-off workflow (removed). When you tag by hand, note that an
annotated tag records your git email; with GitHub's email privacy on, a
private one is rejected (GH007), so tag with the noreply address, as the
commits in this repository do:

```bash
git config user.email rusnino@users.noreply.github.com
git tag -a v0.6.0 <commit> -m "HopLens 0.6.0" && git push origin v0.6.0
```

Pushing more than three tags at once starts no workflows (GitHub creates no
events then), so push them in small groups if the `release` build should run.

### Jobs that get no runner (`requeue`)

GitHub's macOS arm64 runners are sometimes short. A job that no runner takes
within about 15 minutes is cancelled with the annotation "The job was not
acquired by Runner of type hosted even after multiple attempts", and the run
is red although nothing failed — so the version is not tagged.

The `requeue` workflow (`.github/scripts/requeue.sh`) runs after `core`,
`android`, `ios` and `cli-release` finish red. When every job of the run that
did not pass was cancelled that way, it re-runs them (`gh run rerun
--failed`, twice at most), waits for the re-run and, for `core`, `android` or
`ios` on `main`, starts `tag-release` with `require_ci=true`: it tags only an
untagged version, and only when all three are green on that commit. A re-run
started with the workflow token may not start `tag-release` by itself; if it
does, the second run finds the tag and does nothing. A real failure — a test,
a crash, a job that ran and was cancelled — is left alone. After two re-runs
without a runner the run notes it: re-run it by hand,
`gh run rerun <run id> --failed -R rusnino/hoplens`.

GitHub sends no `workflow_run` event for a run that a workflow started with
its token: `cli-release` dispatched by `tag-release`, and `requeue`'s own
re-runs. So `cli-release` asks `requeue` itself: when its macOS build ends
cancelled, its job **Ask requeue about the macOS build** starts `requeue`
by `workflow_dispatch` with its own run id (a dispatch with the workflow
token does start a workflow). `requeue` reads the run's details from the
API, waits for the run to end and re-runs it as above; the job asks only on
the first attempt, since `requeue` follows the later ones itself. Before that
job, a `cli-release` whose macOS build got no runner waited for the sweep
below, which GitHub started hours apart (v0.66.0 and v0.67.0 waited from
15:32 and 15:47 until re-run by hand at 16:22).

`requeue` also runs every 20 minutes as a sweep — in practice when GitHub
gets to scheduled workflows, which was hours apart on 2026-12-18
(`.github/scripts/requeue-sweep.sh`): it re-runs the last 12 hours' runs of
the four workflows that got no runner (twice at most), and when the version
on `main` has no tag yet it starts `tag-release` with `require_ci=true`. By
hand: Actions → requeue → Run workflow (empty run id: the sweep; a run id:
that run).

To need fewer macOS runners, `cli-release` builds both Mac binaries on one
(the Intel one cross-compiled), and a Mac build that waits for a runner
holds up only the Mac archives and the Homebrew formula (below). The
owner's Mac can take the macOS jobs of `main` and of tags when the variable
`MAC_RUNNER` is `self`; pull requests never reach it, and a guard on it
refuses any commit that `main` does not contain
([self-hosted-runner.md](self-hosted-runner.md)).

## Command-line tool (macOS, Linux, Windows)

`hoplens` ([cli.md](cli.md)) has the project's version and ships with every
`vX.Y.Z`. For a new release `tag-release` starts the `cli-release` workflow
(no signing key needed), which:

1. builds `hoplens` (the steps are the composite action
   `.github/actions/cli-build`, used by the job `build-macos` and by the
   matrix job `build-linux-windows`) for `aarch64-apple-darwin` and
   `x86_64-apple-darwin` (one macOS runner), and on each Linux runner
   (x86-64, ARM64) a glibc build (`*-unknown-linux-gnu`, on Ubuntu 22.04,
   so glibc 2.35+) and a static one (`*-unknown-linux-musl`, with `musl-tools` for ring's C code),
   and packs each with `LICENSE-MIT`,
   `LICENSE-APACHE`, `THIRD-PARTY-LICENSES.md` (cargo-about with
   `cli/about.toml`, `.github/scripts/cli-licenses.py`), `docs/cli.md`,
   the manual pages (`man/`, from `hoplens man --dir`) and the completion
   scripts (`complete/`, from `hoplens completions --dir`; both made once
   per runner by the binary that runs there, dated by the commit) into
   `hoplens-<version>-<target>.tar.gz` plus a `.sha256`; from each static
   build `.github/scripts/cli-deb.sh` makes `hoplens_<version>_amd64` /
   `_arm64.deb` (no dependencies; xz, which Debian 11's dpkg can read;
   copyright file, changelog, md5sums, stripped binary, gzipped manual
   pages, completion for bash, zsh and fish; lintian clean); on a Windows runner `x86_64-pc-windows-msvc`, packed
   the same way into `hoplens-<version>-x86_64-pc-windows-msvc.zip` (with
   `hoplens.exe` and `complete/`, no manual pages) after a smoke test of ping, trace and path MTU on loopback
   (the IP Helper API path) and a logged run of `netinfo`, `hosts`,
   `doctor`, `trace` and `mtu` toward the internet;
2. as soon as the Linux and Windows builds are done (`publish-linux-windows`),
   attaches their archives, the `.deb` packages and the `.sha256` files to
   the GitHub Release of the tag and writes `bucket/hoplens.json` in
   [rusnino/scoop-bucket](https://github.com/rusnino/scoop-bucket) through
   the contents API (`.github/scripts/scoop-manifest.py`, with `checkver`
   and `autoupdate`), so `scoop install hoplens` after
   `scoop bucket add rusnino https://github.com/rusnino/scoop-bucket` gets
   the new version. It never moves the bucket back: when two releases are
   tagged close together and the older one finishes last, its manifest is
   left out (a notice in the run);
3. once the macOS build is done too (`publish-macos`), attaches the Mac
   archives and writes `Formula/hoplens.rb` in
   [rusnino/homebrew-tap](https://github.com/rusnino/homebrew-tap) the same
   way (`.github/scripts/homebrew-formula.py`; it names the Mac and the
   Linux archives), so `brew install rusnino/tap/hoplens` gets the new
   version; never moved back either.

When GitHub has no macOS runner for a while, only the Mac archives and the
formula wait; Linux, Windows, the `.deb` packages and Scoop are out already
(before, one publish job waited for every build: v0.60.1's waited half an
hour). A macOS build cancelled for want of a runner is re-run by `requeue`
(above) with "re-run failed jobs", which runs it again together with the
job that needs it, `publish-macos`; the Linux artifacts of the first attempt
are still there for the formula, and `publish-linux-windows`, which passed,
is not run again. Running either publish job again by hand is harmless too:
uploads replace the same files (`--clobber`) and the manifest and formula
are written for the same version.

The tag itself still waits for macOS: `tag-release` needs `core` (its macOS
leg included) and `ios` green on the commit. v0.61.1 waited over three
hours for that on 2026-12-17: `core`'s macOS leg ran at the third attempt,
and the iOS build got no runner three times, so after `requeue`'s two
re-runs it took a re-run by hand (the run → Re-run failed jobs). The
self-hosted Mac ([self-hosted-runner.md](self-hosted-runner.md)) is the way
out; tagging without macOS and iOS is the other one, in the backlog
([ROADMAP.md](../ROADMAP.md)).

Step 3 needs a token that may write to the tap — once:

1. GitHub → Settings → Developer settings → Fine-grained tokens → Generate:
   repository access *Only select repositories* → `rusnino/homebrew-tap`,
   permission *Contents: Read and write*. Note its expiry date.
2. `gh secret set HOMEBREW_TAP_TOKEN -R rusnino/hoplens` and paste it.

Step 2 likewise: a second fine-grained token for `rusnino/scoop-bucket`
(*Contents: Read and write*), then
`gh secret set SCOOP_BUCKET_TOKEN -R rusnino/hoplens`.

Without a secret the archives are still attached and the run notes that
the formula (or the manifest) was not updated; an expired token fails that
step — renew it and re-run the job. Whether GitHub shows the tap's commits made with a personal
token as Verified: check the first one; if not, a GitHub App token instead
of the personal one gives verified commits.

By hand: `gh workflow run cli-release -R rusnino/hoplens --ref vX.Y.Z`
(from a branch it only builds the archives and packages, as run artifacts:
`hoplens-cli-macos`, `hoplens-cli-linux-x86_64`, `hoplens-cli-linux-aarch64`,
`hoplens-cli-windows`).

## Android

### 1. Create the upload key (once, on your machine)

The key never goes into the repository or a chat. Keep the file and its
password in your password manager, with a backup.

```bash
keytool -genkeypair -v -keystore hoplens-upload.jks \
  -keyalg RSA -keysize 4096 -validity 10000 -alias upload \
  -dname "CN=HopLens, O=Ruslan Fomin, C=KZ"
```

With Play App Signing (the default for new apps), Google holds the key that
signs installs; this file is only the *upload* key. If it is ever lost, the
Play Console support can register a new one — but the app's signing key
itself is never at risk.

### 2. Put it into GitHub secrets

```bash
gh secret set HOPLENS_KEYSTORE_BASE64 -R rusnino/hoplens < <(base64 -w0 hoplens-upload.jks)
gh secret set HOPLENS_KEYSTORE_PASSWORD -R rusnino/hoplens   # prompts
gh secret set HOPLENS_KEY_ALIAS -R rusnino/hoplens --body upload
gh secret set HOPLENS_KEY_PASSWORD -R rusnino/hoplens        # prompts
```

(macOS: `base64 -i hoplens-upload.jks` instead of `base64 -w0`.)

### 3. Build

- Manually: `gh workflow run release -R rusnino/hoplens`, or Actions →
  release → Run workflow.
- For every new version, automatically once the upload key is configured:
  `tag-release` starts this build for the new tag and the signed APK is
  attached to its GitHub Release.

The run uploads `hoplens-<version>-<build>.aab` (for Play) and `.apk` (for
direct install). Without the secrets the files end in `-debugsigned`: they
install and run, but Play rejects them. The "Show signing certificate" step
prints the certificate's SHA-256 so you can check which key was used.

### Local signed build

Create `app/android/key.properties` (gitignored):

```properties
storeFile=/absolute/path/to/hoplens-upload.jks
storePassword=…
keyAlias=upload
keyPassword=…
```

then `cd app && flutter build appbundle --release`.

### 4. Google Play (later — needs a Play Console account)

1. Create the app, enable Play App Signing, upload the first `.aab` by hand
   to *Internal testing*.
2. Fill the store listing from [store/listing.md](store/listing.md), Data
   safety from [store/data-safety.md](store/data-safety.md), privacy policy
   URL: `https://github.com/rusnino/hoplens/blob/main/docs/privacy.md`.
3. New personal accounts: run a **closed test with ≥ 12 testers for 14
   continuous days** before applying for production.
4. Automate uploads afterwards with a Play service account key in secrets.

## iOS (later — needs the Apple Developer Program)

The `ios` workflow already proves an unsigned release build. Signing and
TestFlight need: an Apple Developer account ($99/year), an App Store Connect
API key in secrets, and certificates managed with `fastlane match`.

## Before the first store submission

- [ ] Test the release APK on a physical Android phone (ping, traceroute,
      lookups, network info). Release builds are minified with R8; only a
      device run proves nothing native is stripped.
- [ ] Replace the rendered screenshots with real device captures.
- [ ] Play feature graphic (1024×500).

## Repository settings

The About box (description, topics), the tabs the repository uses and its
security features are kept in
[`.github/scripts/repo-settings.sh`](../.github/scripts/repo-settings.sh).
Agent sessions cannot change repository settings, so the owner runs it with
his own `gh` login. The social preview, `docs/social-preview.png`
(1280 × 640), is uploaded by hand: Settings › General › Social preview.
