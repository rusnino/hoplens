#!/usr/bin/env python3
"""Fail when the cryptography crates shipped in the app change.

The encryption inventory (docs/store/encryption.md) and the export
declarations built on it (App Store export compliance, ANSSI in France)
describe the cryptography in the app. This lists the crypto-related crates
in app/rust/Cargo.lock — the bridge crate is what ships — by name and
version line (major, or major.minor below 1.0) and compares them with
docs/store/crypto-crates.txt.

If it fails: review the inventory and whether a declaration needs
updating, then record the new set with
    python3 .github/scripts/check-crypto-crates.py --update
"""
import pathlib
import re
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parents[2]
LOCK = ROOT / "app/rust/Cargo.lock"
LIST = ROOT / "docs/store/crypto-crates.txt"

# Crypto primitives, TLS / QUIC and certificate handling.
CRYPTO = re.compile(
    r"^(ring|aws-lc-.*|openssl.*|boring.*|rustls.*|webpki.*|quinn.*|rcgen|"
    r".*-dalek|sha[0-9-]*|sha1.*|md-?5|hmac|hkdf|pbkdf2|aes.*|chacha20.*|"
    r"poly1305|ghash|polyval|curve25519.*|ed25519.*|x25519.*|p256|p384|p521|"
    r"rsa|blake[23].*|cipher|crypto-common|digest|signature|universal-hash|"
    r"subtle|der|spki|pkcs[0-9]+|x509.*|yasna|native-tls|security-framework.*|"
    r"schannel)$"
)

HEADER = """\
# Cryptography crates shipped in the app (app/rust/Cargo.lock), checked in
# CI by .github/scripts/check-crypto-crates.py. A change here means: review
# docs/store/encryption.md and the export declarations built on it.
"""


def line(version: str) -> str:
    parts = version.split(".")
    return ".".join(parts[:2]) if parts[0] == "0" else parts[0]


def current() -> list[str]:
    lock = tomllib.loads(LOCK.read_text())
    return sorted(
        {
            f"{p['name']} {line(p['version'])}"
            for p in lock["package"]
            if CRYPTO.match(p["name"])
        }
    )


def main() -> int:
    now = current()
    if "--update" in sys.argv:
        LIST.write_text(HEADER + "".join(f"{c}\n" for c in now))
        print(f"Wrote {LIST.relative_to(ROOT)}: {len(now)} crates")
        return 0
    recorded = [
        l.strip()
        for l in LIST.read_text().splitlines()
        if l.strip() and not l.startswith("#")
    ]
    added = sorted(set(now) - set(recorded))
    removed = sorted(set(recorded) - set(now))
    if not added and not removed:
        print(f"Cryptography crates unchanged ({len(now)}).")
        return 0
    for c in added:
        print(f"::error::new cryptography crate: {c}")
    for c in removed:
        print(f"::error::cryptography crate gone: {c}")
    print(
        "Review docs/store/encryption.md (and the export declarations), then "
        "run: python3 .github/scripts/check-crypto-crates.py --update"
    )
    return 1


if __name__ == "__main__":
    sys.exit(main())
