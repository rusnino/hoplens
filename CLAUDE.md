# HopLens — notes for coding agents

Mobile network diagnostics app: Flutter UI (`app/`) + Rust networking core (`core/`).

## Commands

```bash
cd core && cargo fmt --all && cargo clippy --all-targets -- -D warnings && cargo test
cd app && flutter analyze && flutter test
```

Run both before every commit. CI (`.github/workflows/`) runs the same checks
plus Android APK and unsigned iOS builds on GitHub-hosted runners.

## Rules

- No raw sockets and nothing that needs root: the code must work inside an
  iOS/Android app sandbox. Read `docs/probing.md` before touching `core/probe`.
- Keep `core/` free of Flutter/mobile dependencies; bindings go in a separate
  bridge crate (flutter_rust_bridge, not added yet).
- Flutter: import `package:material_ui/material_ui.dart`
  (`package:flutter/material.dart` is deprecated since Flutter 3.47).
- License is MIT OR Apache-2.0. Code taken from `ttl`/`xfr` (same dual license)
  keeps its copyright notice. Do not copy GPL/AGPL code.
- Never commit signing keys, keystores, provisioning profiles or API keys —
  they live in GitHub Actions secrets.
- Bundle ID / application ID: `io.github.rusnino.hoplens`.
