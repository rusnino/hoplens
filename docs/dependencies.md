# Dependencies and version numbers

HopLens updates its dependencies once a month in a patch release, and sooner
for security advisories; every build also gets a new build number. What is
set up so far: [ROADMAP.md](../ROADMAP.md), backlog "Dependencies and
toolchains".

## Version numbers

Shown as **0.6.2 (1048)**: `MAJOR.MINOR.PATCH` plus a build number.

| Change | What moves |
|---|---|
| New user-facing feature | minor: 0.6.1 → 0.7.0 |
| Fix, or a dependency update that ships in the app | patch: 0.6.1 → 0.6.2 |
| Any new build of the same code (CI, TestFlight, internal testing) | build number only: (1047) → (1048) |
| Update that does not reach the app (CI actions, test-only crates) | nothing |

- The build number is the `release` workflow's run number
  (`--build-number`), so it only grows. It becomes Android's `versionCode` and
  iOS's `CFBundleVersion`; test builds of one version differ only in it.
- Why not `0.6.1.1048`: the App Store version takes at most three numbers and
  Android's `versionCode` is a single integer. The fourth number already
  exists — it is the build number.
- Once a version is live in a store, the next submission needs a higher one,
  so a dependency update that reaches users is a patch release with notes.

## What gets updated

| What | Files | How |
|---|---|---|
| Rust crates | `core/Cargo.lock`, `app/rust/Cargo.lock` | `cargo update` (semver-compatible); major versions by hand |
| Dart packages | `app/pubspec.lock` | `flutter pub upgrade`; `flutter pub outdated` shows majors |
| flutter_rust_bridge | pinned in `app/rust/Cargo.toml` (`=2.13.0`) and `app/pubspec.yaml` | both together, then `flutter_rust_bridge_codegen generate` |
| Toolchains | Flutter, Rust, Xcode, Android SDK and NDK | CI follows `stable` today; pinning is in the backlog |
| CI actions | `.github/workflows/` | by hand today; Dependabot is in the backlog |

## Cadence

- **Monthly**: everything within compatible version ranges, then a patch
  release.
- **Security advisories** (RustSec, GitHub): a patch release as soon as the
  affected code ships in the app.
- **Major upgrades** (Flutter, rustls / quinn / xfr, Gradle and AGP): their
  own task. When they change behaviour or need code changes, they go into a
  minor release.

## One dependency release, step by step

1. `cd core && cargo update`, `cd app/rust && cargo update`,
   `cd app && flutter pub upgrade`.
2. Licences screen data: `python3 app/tool/rust_licenses.py` (CI fails
   without it).
3. flutter_rust_bridge moved: `cd app && flutter_rust_bridge_codegen generate`.
4. Crypto crates moved (rustls, ring, quinn, xfr, chacha20poly1305, hkdf,
   hmac, sha2): update [store/encryption.md](store/encryption.md). A new
   algorithm or protocol may need an updated ANSSI declaration.
5. All checks from `CLAUDE.md` and the device tests
   ([testing.md](testing.md)); for risky updates also a run on the physical
   iPhone and Android phone.
6. Patch bump in the three version files, `docs/releases/vX.Y.Z.md` with the
   notable updates under "Changed", push. `tag-release` tags the commit once
   CI is green.

## Pins

- `rcgen = "=0.14.10"` in `core/bandwidth`: 0.14.12 breaks xfr's QUIC
  certificate — [bandwidth.md](bandwidth.md). Check before lifting.
- `flutter_rust_bridge = "=2.13.0"`: the Rust crate, the Dart package and
  the generated bindings must match.
