# HopLens — notes for coding agents

Mobile network diagnostics app: Flutter UI (`app/`) + Rust networking core
(`core/`), plus the `hoplens` command-line tool (`cli/`, macOS / Linux /
Windows) on the same core — `docs/cli.md`; desktop plans in `docs/desktop.md`.

## Commands

```bash
cd core && cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test   # includes ../cli
cd app/rust && cargo clippy -- -D warnings
cd app && flutter analyze && flutter test
```

Run the Rust checks with the toolchain CI pins (`RUST_VERSION` in
`.github/workflows/core.yml`), e.g. `rustup override set 1.100.1` in the
repo: a newer or older clippy has other lints, and CI fails on them.

After changing `app/rust/src/api/*.rs`, regenerate bindings and commit them:
`cd app && flutter_rust_bridge_codegen generate` (CI fails on drift).
Screenshots: `cd app && flutter test screenshots --update-goldens`.
After a dependency change in `app/rust/Cargo.lock`, regenerate the Open-source
licenses data and commit it: `python3 app/tool/rust_licenses.py` (needs
`cargo install cargo-about --version 0.9.3 --locked --features cli`; CI fails
on drift). A crate whose licence cargo-about cannot read needs a `clarify`
entry in `app/rust/about.toml`; never add GPL or AGPL to its accepted list.
Security advisories for the shipped crates:
`cargo deny --manifest-path app/rust/Cargo.toml check advisories`, and for the
CLI `cargo deny --manifest-path cli/Cargo.toml --config cli/deny.toml check
advisories` (daily in CI). Triage by exposure and every `ignore` in a
`deny.toml` needs a reason — `docs/dependencies.md`.

Run both before every commit. CI (`.github/workflows/`) runs the same checks
plus Android APK and unsigned iOS builds on GitHub-hosted runners.

## Rules

- No raw sockets and nothing that needs root: the code must work inside an
  iOS/Android app sandbox. This is about `core/`: the CLI (`cli/`) is a thin
  adapter over it like `app/rust`, and anything desktop-only that needs
  privileges stays out of `core/`. Read `docs/probing.md` before touching
  `core/probe` and `docs/scanning.md` before touching `core/scan`.
- Keep `core/` free of Flutter/mobile dependencies. `app/rust` (bridge crate)
  only adapts types; networking logic belongs in `core/`.
- UI talks to the network only through `NetEngine` (`app/lib/net/`), so
  widget tests and screenshots use `FakeNetEngine` (`app/test/`) without the
  native lib. New network features: add to `NetEngine`, `RustNetEngine` and
  `FakeNetEngine` together.
- Tests that need the real internet are gated by `HOPLENS_LIVE=1`; tests that
  need root/netns by `HOPLENS_NETNS=1`. Plain `cargo test` must pass offline.
- Flutter: import `package:material_ui/material_ui.dart`
  (`package:flutter/material.dart` is deprecated since Flutter 3.47).
- Platform guidelines are a product requirement: on iOS the UI must follow
  Apple's Human Interface Guidelines, on Android Google's Material Design 3
  and Android app quality guidelines. Use platform-adaptive widgets
  (Cupertino on iOS, Material on Android) for navigation, controls, dialogs
  and sheets; custom visuals (charts) may be shared. See
  `docs/ux/ux-review.md` §6. No "coming soon" placeholders in the UI.
  Build screens from `app/lib/ui/adaptive.dart` (`AdaptivePage`,
  `PrimaryAction`, `AdaptiveSegmented`, `AdaptiveTextField`,
  `AdaptiveSection`/`AdaptiveTile`, `showActionSheet`, `showNotice`) instead
  of raw `Scaffold`/`AppBar`/`SnackBar`; branch on `isApple(context)`, never
  `dart:io` `Platform`. Widget tests run with `variant: both` (Android and
  iOS); screenshots render both into `docs/screenshots/{android,ios}/`.
- Accessibility (`docs/accessibility.md`): screens must lay out at 200 % text
  on a 375-pt screen, drawn charts get a `ChartSemantics` description, icon
  buttons a name. Add new screens to `app/test/accessibility_test.dart`.
- License is MIT OR Apache-2.0. Code taken from `ttl`/`xfr` (same dual license)
  keeps its copyright notice. Do not copy GPL/AGPL code.
- Agent sessions act on GitHub as Ruslan (the API sees `rusnino`, an admin),
  so the repository's settings cannot tell them from him: never merge a pull
  request, push to `main`, create, move or delete a tag, change repository
  settings or variables, or register a runner — he does
  (`.github/scripts/repo-settings.sh`, `docs/self-hosted-runner.md`).
  Re-running a failed job and starting a workflow on your own branch are
  fine. Jobs of `main` may run on his Mac: keep secrets off the jobs that
  can go there.
- Two sessions often work at once: one on the app (`app/`, the bridge
  `app/rust`), one on the CLI and the desktop (`cli/`, `docs/desktop.md`).
  `core/` is shared: keep changes there additive, say in the pull request
  what else uses the code it touches, and move logic both need into
  `core/` rather than writing it twice. A version number is taken when the
  pull request is merged, not when it is opened: before asking for the
  merge, rebase on `main` and renumber to the next free version (the three
  version files, the release notes' file name, the ROADMAP row).
- Never commit signing keys, keystores, provisioning profiles or API keys —
  they live in GitHub Actions secrets.
- Commits: author Ruslan Fomin (`git commit --author="Ruslan Fomin
  <rusnino@users.noreply.github.com>"`), committer left as the agent
  session's own identity. Cloud sessions sign commits with that identity's
  key, so GitHub shows them as Verified and credits the author; overriding
  `user.name` / `user.email` (or `-c user.*`) breaks the verification.
- Bundle ID / application ID: `io.github.rusnino.hoplens`.
- Versioning: every new user-facing feature bumps the minor version (fixes
  and dependency updates that ship bump the patch; the build number comes
  from CI — `docs/dependencies.md`) in all three places together — `app/pubspec.yaml`
  (`version:`; keep `+1`, CI sets the build number), `core/Cargo.toml`
  (`[workspace.package] version`, which the CLI inherits) and
  `app/rust/Cargo.toml`. Mark the feature in `ROADMAP.md`. Write the release notes in the same commit:
  `docs/releases/vX.Y.Z.md` (Added / Changed / Known limits). When CI is
  green on that commit, the `tag-release` workflow tags it, publishes the
  GitHub Release and starts the CLI build (`cli-release`) automatically
  (agent sessions cannot push tags or create releases themselves) — see
  `docs/release.md`. Check that run after pushing. A job cancelled because no
  macOS runner took it is re-run by the `requeue` workflow (twice at most).
- Ideas and follow-ups that come up while working (limitations, "later",
  "possible follow-up") go into the **Backlog** of `ROADMAP.md` as checklist items,
  with a link to the doc that explains them — not only into `docs/`. When a
  backlog item is picked up, move it into a release row of the roadmap; one
  finished without a release (CI, tooling) goes to **Done outside a
  release** at its end. Checks only a real phone can make go under **On real
  devices**.
