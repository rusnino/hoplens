# Releasing HopLens

## Versions

`app/pubspec.yaml` holds the version name (`0.1.0`). The build number
(Android `versionCode`, iOS build) is the GitHub Actions run number of the
`release` workflow, so it only goes up. A `v0.1.1` tag overrides the name.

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
- From a tag: `git tag v0.1.0 && git push origin v0.1.0` — also publishes a
  GitHub Release with the signed APK.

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
