#!/usr/bin/env python3
"""Regenerate app/assets/licenses/rust.json for the Open-source licenses
screen: the licences of the Rust crates linked into the app, collected by
cargo-about from app/rust (settings in app/rust/about.toml).

    python3 app/tool/rust_licenses.py          # rewrite the asset
    python3 app/tool/rust_licenses.py --check  # fail if it is stale (CI)

Needs cargo-about 0.9.3:
    cargo install cargo-about --version 0.9.3 --locked --features cli
"""
import argparse
import difflib
import json
import pathlib
import subprocess
import sys

APP = pathlib.Path(__file__).resolve().parents[1]
BRIDGE = APP / "rust"
ASSET = APP / "assets" / "licenses" / "rust.json"
CARGO_ABOUT = "0.9.3"  # also pinned in .github/workflows/core.yml
OWN_PREFIX = "hoplens"  # our own crates: covered by HopLens's licence


def run(*args: str) -> str:
    proc = subprocess.run(args, cwd=BRIDGE, capture_output=True, text=True)
    if proc.returncode != 0:
        sys.stderr.write(proc.stderr)
        sys.exit(f"failed: {' '.join(args)}")
    return proc.stdout


def generate() -> str:
    version = run("cargo", "about", "--version").split()[-1]
    if version != CARGO_ABOUT:
        sys.exit(f"cargo-about {CARGO_ABOUT} is required (found {version}): "
                 f"cargo install cargo-about --version {CARGO_ABOUT} --locked --features cli")
    run("cargo", "fetch", "--locked")
    # --frozen: no network, so the output depends only on Cargo.lock.
    model = json.loads(run("cargo", "about", "generate", "--format", "json",
                           "--frozen", "--fail", "-c", "about.toml"))
    licenses = []
    for lic in model["licenses"]:
        crates = sorted(
            {f"{u['crate']['name']} {u['crate']['version']}" for u in lic["used_by"]
             if not u["crate"]["name"].startswith(OWN_PREFIX)},
            key=str.lower)
        if crates:
            text = lic["text"].replace("\r\n", "\n").rstrip() + "\n"
            licenses.append({"id": lic["id"], "crates": crates, "text": text})
    licenses.sort(key=lambda entry: (entry["crates"][0].lower(), entry["id"]))
    data = {"generator": f"cargo-about {CARGO_ABOUT} (app/tool/rust_licenses.py)",
            "licenses": licenses}
    return json.dumps(data, ensure_ascii=False, indent=1) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--check", action="store_true",
                        help="exit 1 if the committed asset differs from a fresh run")
    args = parser.parse_args()
    fresh = generate()
    if args.check:
        current = ASSET.read_text(encoding="utf-8") if ASSET.exists() else ""
        if current != fresh:
            diff = difflib.unified_diff(current.splitlines(), fresh.splitlines(),
                                        "committed", "fresh", lineterm="", n=1)
            print("\n".join(list(diff)[:60]))
            sys.exit(f"{ASSET.relative_to(APP.parent)} is out of date: "
                     "run python3 app/tool/rust_licenses.py and commit it")
        print(f"{ASSET.relative_to(APP.parent)} is up to date")
        return
    ASSET.parent.mkdir(parents=True, exist_ok=True)
    ASSET.write_text(fresh, encoding="utf-8")
    count = len(json.loads(fresh)["licenses"])
    print(f"wrote {ASSET.relative_to(APP.parent)}: {count} licence texts")


if __name__ == "__main__":
    main()
