# Contributing to HopLens

Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md)
(Contributor Covenant 2.1).

## Problems and ideas

- **A bug:** About › Report a problem in the app, or Share › Report a
  problem on a result, opens the bug form with the version, system and
  device filled in ([docs/feedback.md](docs/feedback.md)). The form is also
  under Issues › New issue. Issues are public: leave out addresses and names
  you want to keep private.
- **A security problem:** privately, as [SECURITY.md](SECURITY.md) says.
- **An idea:** an issue. What is planned is in [ROADMAP.md](ROADMAP.md).

## Code

The rules for changes are in [CLAUDE.md](CLAUDE.md) (written for coding
agents, the same for people). In short:

- `core/` is the Rust networking engine: no raw sockets, nothing that needs
  root, no Flutter or mobile dependencies. `app/rust` and `cli/` only adapt
  it.
- The UI follows Apple's Human Interface Guidelines on iOS and Material 3 on
  Android, built from `app/lib/ui/adaptive.dart`; screens lay out at 200 %
  text ([docs/accessibility.md](docs/accessibility.md)).
- Tests run offline; tests that need the internet or root are gated
  ([docs/testing.md](docs/testing.md)).

Before a pull request, run the checks CI runs (its template has the
checklist):

```bash
cd core && cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test
cd app/rust && cargo clippy -- -D warnings
cd app && flutter analyze && flutter test
```

with the Rust toolchain that `.github/workflows/core.yml` pins. A
user-facing change also updates the version, `ROADMAP.md` and the release
notes ([docs/release.md](docs/release.md)); a maintainer can do that part
when merging.

## License

HopLens is licensed under MIT OR Apache-2.0 ([LICENSE-MIT](LICENSE-MIT),
[LICENSE-APACHE](LICENSE-APACHE)). Unless you say otherwise, what you
contribute is licensed the same way. Do not bring in GPL or AGPL code.
