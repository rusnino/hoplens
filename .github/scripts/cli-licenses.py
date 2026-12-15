#!/usr/bin/env python3
"""Print THIRD-PARTY-LICENSES.md for the `hoplens` CLI release archives: the
licences of the Rust crates linked into it, collected by cargo-about from
cli/ (settings in cli/about.toml). Run from the repository root:

    python3 .github/scripts/cli-licenses.py > THIRD-PARTY-LICENSES.md

Needs cargo-about 0.9.3 (as app/tool/rust_licenses.py):
    cargo install cargo-about --version 0.9.3 --locked --features cli
"""
import json
import subprocess
import sys

OWN_PREFIX = "hoplens"  # our own crates: covered by HopLens's licence


def main() -> None:
    proc = subprocess.run(
        ["cargo", "about", "generate", "--format", "json", "--locked", "--fail",
         "-c", "cli/about.toml", "--manifest-path", "cli/Cargo.toml"],
        capture_output=True, text=True)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr)
        sys.exit("cargo about failed")
    model = json.loads(proc.stdout)
    sections = []
    for lic in model["licenses"]:
        crates = sorted(
            {f"{u['crate']['name']} {u['crate']['version']}" for u in lic["used_by"]
             if not u["crate"]["name"].startswith(OWN_PREFIX)},
            key=str.lower)
        if crates:
            text = lic["text"].replace("\r\n", "\n").rstrip()
            sections.append((crates, lic["id"], text))
    sections.sort(key=lambda s: (s[0][0].lower(), s[1]))
    out = ["# Third-party licenses", "",
           "The `hoplens` command-line tool is MIT OR Apache-2.0 (LICENSE-MIT, "
           "LICENSE-APACHE). It includes these Rust crates, under these licenses.", ""]
    for crates, lid, text in sections:
        out += [f"## {lid}: {', '.join(crates)}", "", "```text", text, "```", ""]
    sys.stdout.write("\n".join(out))


if __name__ == "__main__":
    main()
