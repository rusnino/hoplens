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
```

Re-running for an existing tag only refreshes the notes and flags. A tag
pushed by a workflow does not start other workflows, but a dispatch does:
when it publishes a new release and the upload key is in the secrets,
`tag-release` starts the `release` build for the tag, which attaches the
signed APK. Without the key it skips that build (a notice in the run says
so). To build by hand: `gh workflow run release -R rusnino/hoplens --ref vX.Y.Z`.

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
