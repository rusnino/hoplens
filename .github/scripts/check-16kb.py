#!/usr/bin/env python3
"""Check that an APK's 64-bit native libraries support 16 KB pages.

Google Play requires it for apps targeting Android 15+: every PT_LOAD
segment of lib/arm64-v8a and lib/x86_64 *.so files aligned to at least
16 KB, and libraries stored uncompressed in the APK placed at 16 KB
offsets. Usage: check-16kb.py app.apk
"""
import struct
import sys
import zipfile

PAGE = 16 * 1024
PT_LOAD = 1


def load_alignments(elf: bytes) -> list[int]:
    if elf[:4] != b"\x7fELF" or elf[4] != 2:  # 64-bit only
        raise ValueError("not a 64-bit ELF file")
    little = elf[5] == 1
    order = "<" if little else ">"
    (phoff,) = struct.unpack_from(order + "Q", elf, 0x20)
    phentsize, phnum = struct.unpack_from(order + "HH", elf, 0x36)
    aligns = []
    for i in range(phnum):
        base = phoff + i * phentsize
        (p_type,) = struct.unpack_from(order + "I", elf, base)
        if p_type == PT_LOAD:
            (p_align,) = struct.unpack_from(order + "Q", elf, base + 0x30)
            aligns.append(p_align)
    return aligns


def data_offset(apk: zipfile.ZipFile, info: zipfile.ZipInfo) -> int:
    fp = apk.fp
    fp.seek(info.header_offset)
    header = fp.read(30)
    name_len, extra_len = struct.unpack_from("<HH", header, 26)
    return info.header_offset + 30 + name_len + extra_len


def main(path: str) -> int:
    problems = []
    checked = 0
    with zipfile.ZipFile(path) as apk:
        for info in apk.infolist():
            name = info.filename
            if not name.endswith(".so") or not (
                name.startswith("lib/arm64-v8a/") or name.startswith("lib/x86_64/")
            ):
                continue
            checked += 1
            small = [a for a in load_alignments(apk.read(info)) if a < PAGE]
            if small:
                problems.append(f"{name}: LOAD segments aligned to {min(small)} bytes")
            if info.compress_type == zipfile.ZIP_STORED:
                offset = data_offset(apk, info)
                if offset % PAGE:
                    problems.append(f"{name}: stored at offset {offset}, not 16 KB-aligned")
    if checked == 0:
        print(f"::error::no 64-bit native libraries in {path}")
        return 1
    for p in problems:
        print(f"::error::{p}")
    if problems:
        return 1
    print(f"{checked} 64-bit native libraries support 16 KB pages.")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
