#!/usr/bin/env python3
"""Check an iOS app's required-reason API use against its privacy manifests.

Apple rejects uploads (ITMS-91053) when a binary references a "required
reason" API that no privacy manifest declares. This script lists the
undefined symbols of every Mach-O binary in the app bundle (`nm -u`), maps
them to Apple's API categories, and checks that each category is declared:
by the framework's own PrivacyInfo.xcprivacy if it ships one (Flutter and
most plugins do), otherwise by the app's (ios/Runner/PrivacyInfo.xcprivacy).

Usage: check-privacy-manifest.py build/ios/iphoneos/Runner.app
Exit 1 if the app manifest misses a category one of its binaries needs.
Only C-level symbols are visible to `nm`; Objective-C/Swift uses such as
`systemUptime` or `activeInputModes` are not detected (HopLens has none).
"""

import os
import plistlib
import subprocess
import sys

# https://developer.apple.com/documentation/bundleresources/describing-use-of-required-reason-api
CATEGORIES = {
    "NSPrivacyAccessedAPICategoryFileTimestamp": {
        "_stat", "_fstat", "_fstatat", "_lstat",
        "_getattrlist", "_getattrlistbulk", "_fgetattrlist", "_getattrlistat",
    },
    "NSPrivacyAccessedAPICategorySystemBootTime": {"_mach_absolute_time"},
    "NSPrivacyAccessedAPICategoryDiskSpace": {
        "_statfs", "_statvfs", "_fstatfs", "_fstatvfs",
    },
    "NSPrivacyAccessedAPICategoryUserDefaults": {"_OBJC_CLASS_$_NSUserDefaults"},
}


def declared(manifest):
    with open(manifest, "rb") as f:
        data = plistlib.load(f)
    return {
        entry.get("NSPrivacyAccessedAPIType")
        for entry in data.get("NSPrivacyAccessedAPITypes", [])
    }


def used(binary):
    out = subprocess.run(
        ["nm", "-u", binary], capture_output=True, text=True, check=False
    ).stdout
    symbols = {line.strip().split()[-1] for line in out.splitlines() if line.strip()}
    # On macOS some names carry a $INODE64 suffix; iOS arm64 has none.
    symbols |= {s.split("$INODE64")[0] for s in symbols}
    return {
        cat: sorted(symbols & names) for cat, names in CATEGORIES.items()
        if symbols & names
    }


def is_macho(path):
    try:
        with open(path, "rb") as f:
            magic = f.read(4)
    except OSError:
        return False
    return magic in (
        b"\xcf\xfa\xed\xfe", b"\xfe\xed\xfa\xcf",  # 64-bit
        b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xce",  # 32-bit
        b"\xca\xfe\xba\xbe",                       # universal
    )


def binaries(app):
    """(binary, own manifest or None) for the app and its frameworks."""
    name = os.path.splitext(os.path.basename(app.rstrip("/")))[0]
    yield os.path.join(app, name), None
    frameworks = os.path.join(app, "Frameworks")
    if not os.path.isdir(frameworks):
        return
    for entry in sorted(os.listdir(frameworks)):
        path = os.path.join(frameworks, entry)
        if entry.endswith(".framework"):
            binary = os.path.join(path, entry[: -len(".framework")])
            own = None
            for root, _, files in os.walk(path):
                if "PrivacyInfo.xcprivacy" in files:
                    own = os.path.join(root, "PrivacyInfo.xcprivacy")
                    break
            if is_macho(binary):
                yield binary, own
        elif entry.endswith(".dylib") and is_macho(path):
            yield path, None


def main():
    app = sys.argv[1]
    app_manifest = os.path.join(app, "PrivacyInfo.xcprivacy")
    if not os.path.isfile(app_manifest):
        print(f"::error::{app_manifest} is missing from the app bundle")
        return 1
    app_declared = declared(app_manifest)

    rows, missing = [], set()
    for binary, own in binaries(app):
        rel = os.path.relpath(binary, app)
        cats = used(binary)
        covered_by = os.path.relpath(own, app) if own else "app manifest"
        have = declared(own) if own else app_declared
        for cat, syms in sorted(cats.items()):
            ok = cat in have
            if not ok and own is None:
                missing.add(cat)
            status = "ok" if ok else ("MISSING" if own is None else "not declared by its own manifest")
            rows.append((rel, cat.replace("NSPrivacyAccessedAPICategory", ""), ", ".join(syms), covered_by, status))
        if not cats:
            rows.append((rel, "—", "", covered_by, "ok"))

    lines = [
        "### Required-reason APIs (privacy manifest check)",
        "",
        "| Binary | Category | Symbols | Declared by | Status |",
        "|---|---|---|---|---|",
    ] + [f"| {a} | {b} | {c} | {d} | {e} |" for a, b, c, d, e in rows]
    report = "\n".join(lines)
    print(report)
    summary = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary:
        with open(summary, "a") as f:
            f.write(report + "\n")

    for cat in sorted(missing):
        print(f"::error::Add {cat} with an approved reason to app/ios/Runner/PrivacyInfo.xcprivacy")
    return 1 if missing else 0


if __name__ == "__main__":
    sys.exit(main())
