<!-- Thank you! How changes are made here: CONTRIBUTING.md and CLAUDE.md. -->

## What and why

<!-- What changes for the user or in the code, and why. Link the issue: Fixes #123. -->

## How it was checked

<!-- Devices or simulators, and the tests run; live tests too, if any
     (HOPLENS_LIVE=1, HOPLENS_NETNS=1). A UI change: a screenshot on iOS and
     on Android. -->

## Checklist

- [ ] The checks CI runs pass: `cargo fmt`, `cargo clippy -- -D warnings` and `cargo test` in `core/`, `cargo clippy` in `app/rust`, `flutter analyze` and `flutter test` in `app/`
- [ ] UI: each platform follows its guidelines (Apple HIG, Material 3), the screen lays out at 200 % text, screenshots are updated (`flutter test screenshots --update-goldens`)
- [ ] `core/`: no raw sockets, nothing that needs root, no Flutter dependencies; a new network feature is in `NetEngine`, `RustNetEngine` and `FakeNetEngine`
- [ ] Generated files are regenerated: bindings after `app/rust/src/api`, licence data after `app/rust/Cargo.lock`
- [ ] User-facing: version, `ROADMAP.md` and `docs/releases/` updated, or left to the maintainer
- [ ] No keys, secrets or personal data (addresses, names) in the change
- [ ] My contribution is licensed under MIT OR Apache-2.0 and has no GPL or AGPL code

<!-- Tick what applies; an item that does not apply can stay empty. -->
