#!/usr/bin/env python3
"""Rebuild the offline map data of a trace (docs/trace-map.md):

- app/assets/geo/ip-countries.bin: which country each IPv4 range and each
  IPv6 /64 is registered in, from the IP to Country Lite database by DB-IP
  (https://db-ip.com, CC BY 4.0), as repackaged monthly by ip-location-db
  (https://github.com/sapics/ip-location-db, dbip-country/);
- app/assets/geo/world.bin: the countries' outlines (Natural Earth 1:110m)
  and a point and English name for every country (Natural Earth 1:10m),
  both public domain (https://www.naturalearthdata.com).

    python3 app/tool/geo_data.py              # download and rewrite
    python3 app/tool/geo_data.py --from DIR   # from saved files: DIR holds
        dbip-country-ipv4.csv, dbip-country-ipv6.csv,
        ne_110m_admin_0_countries.geojson, ne_10m_admin_0_countries.geojson

Both files are gzip with a small binary layout (below), read by
app/lib/trace/geo.dart. The app never contacts DB-IP or Natural Earth: it
ships this snapshot. Changes to DB-IP's data: ranges joined into a table of
range starts (IPv6 by /64, each /64 taking the country of most of it).

ip-countries.bin: "HLIP", version 1, u8 length + the date fetched (ASCII),
u8 country count + 2-letter codes (index 0 = "ZZ", none); then for IPv4
u32 count + (varint delta of the range start, u8 country) each, from
0.0.0.0, and the same for IPv6 with the top 64 bits of the start.

world.bin: "HLWD", version 1, u16 country count + (2-letter code, u8 length
+ UTF-8 name, i16 longitude and latitude in 1/100 degree) each; u16 shape
count + (2-letter code or "--", u16 ring count, rings of u16 point count
+ zigzag varint deltas of longitude and latitude in 1/10 degree) each.
All integers big-endian.
"""
import argparse
import datetime
import gzip
import ipaddress
import json
import pathlib
import struct
import sys
import urllib.request
from collections import Counter

RAW = "https://raw.githubusercontent.com"
SOURCES = {
    "dbip-country-ipv4.csv": f"{RAW}/sapics/ip-location-db/main/dbip-country/dbip-country-ipv4.csv",
    "dbip-country-ipv6.csv": f"{RAW}/sapics/ip-location-db/main/dbip-country/dbip-country-ipv6.csv",
    "ne_110m_admin_0_countries.geojson": f"{RAW}/nvkelso/natural-earth-vector/master/geojson/ne_110m_admin_0_countries.geojson",
    "ne_10m_admin_0_countries.geojson": f"{RAW}/nvkelso/natural-earth-vector/master/geojson/ne_10m_admin_0_countries.geojson",
}
ASSETS = pathlib.Path(__file__).resolve().parents[1] / "assets" / "geo"

# Shorter names than Natural Earth's NAME_EN.
NAMES = {
    "US": "United States",
    "CD": "DR Congo",
    "CI": "Côte d'Ivoire",
    "CN": "China",
    "FM": "Micronesia",
}

# Places Natural Earth keeps inside another country (France's overseas
# departments, Norway's Svalbard…) or leaves out: a point near the main
# island or town, and the name.
EXTRA = {
    "BQ": ("Caribbean Netherlands", -68.27, 12.15),
    "BV": ("Bouvet Island", 3.36, -54.42),
    "CC": ("Cocos (Keeling) Islands", 96.84, -12.17),
    "CX": ("Christmas Island", 105.62, -10.49),
    "GF": ("French Guiana", -53.0, 4.0),
    "GP": ("Guadeloupe", -61.58, 16.25),
    "MQ": ("Martinique", -61.02, 14.64),
    "RE": ("Réunion", 55.53, -21.11),
    "SJ": ("Svalbard and Jan Mayen", 15.65, 78.22),
    "TK": ("Tokelau", -171.85, -9.2),
    "YT": ("Mayotte", 45.17, -12.83),
}


def read(src, name):
    if src:
        return (pathlib.Path(src) / name).read_bytes()
    with urllib.request.urlopen(SOURCES[name], timeout=120) as r:
        return r.read()


def varint(n):
    out = bytearray()
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            return bytes(out)


def zigzag(n):
    return (n << 1) ^ (n >> 63)


def ranges(text):
    rows = []
    for line in text.decode().splitlines():
        if not line.strip():
            continue
        a, b, cc = line.strip().split(",")
        if len(cc) != 2 or not cc.isalpha():
            sys.exit(f"bad country code in: {line}")
        rows.append((int(ipaddress.ip_address(a)), int(ipaddress.ip_address(b)), cc.upper()))
    rows.sort()
    return rows


def blocks(rows, shift):
    """Ranges in blocks of 2**shift addresses: a block split between
    countries takes the one that holds most of it."""
    if shift == 0:
        return [(a, b, c) for a, b, c in rows]
    out, partial = [], {}
    for a, b, c in rows:
        first, last = a >> shift, b >> shift
        if a & ((1 << shift) - 1) or first == last:
            end = min(b, ((first + 1) << shift) - 1)
            partial.setdefault(first, Counter())[c] += end - a + 1
            first += 1
        if first <= last and (b + 1) & ((1 << shift) - 1):
            partial.setdefault(last, Counter())[c] += b - (last << shift) + 1
            last -= 1
        if first <= last:
            out.append((first, last, c))
    out += [(k, k, cnt.most_common(1)[0][0]) for k, cnt in partial.items()]
    out.sort()
    merged = []
    for a, b, c in out:
        if merged and a <= merged[-1][1]:
            a = merged[-1][1] + 1
            if a > b:
                continue
        if merged and merged[-1][2] == c and merged[-1][1] + 1 == a:
            merged[-1] = (merged[-1][0], b, c)
        else:
            merged.append((a, b, c))
    return merged


def table(rows, index):
    """(start, country index) from 0, gaps as "ZZ"; neighbours of one
    country joined."""
    entries, end = [], 0
    for a, b, c in rows:
        if a > end:
            entries.append((end, 0))
        entries.append((a, index[c]))
        end = b + 1
    entries.append((end, 0))
    joined = []
    for s, i in entries:
        if joined and joined[-1][1] == i:
            continue
        joined.append((s, i))
    out = bytearray(struct.pack(">I", len(joined)))
    last = 0
    for s, i in joined:
        out += varint(s - last) + bytes([i])
        last = s
    return len(joined), bytes(out)


def code_of(p):
    for key in ("ISO_A2_EH", "ISO_A2"):
        c = str(p.get(key) or "")
        if len(c) == 2 and c.isalpha():
            return c.upper()
    return None


def world(ne110, ne10, codes):
    named = {}
    for f in json.loads(ne10)["features"]:
        p = f["properties"]
        c = code_of(p)
        if c is None or p.get("LABEL_X") is None:
            continue
        pop = p.get("POP_EST") or 0
        if c in named and named[c][3] >= pop:
            continue
        named[c] = (NAMES.get(c, p.get("NAME_EN") or p["NAME"]), p["LABEL_X"], p["LABEL_Y"], pop)
    for c, (name, x, y) in EXTRA.items():
        named.setdefault(c, (name, x, y, 0))
    missing = sorted(set(codes) - set(named) - {"ZZ"})
    if missing:
        sys.exit(f"no point for {missing}: add them to EXTRA")
    out = bytearray(b"HLWD\x01")
    keep = sorted(c for c in named if c in codes)
    out += struct.pack(">H", len(keep))
    for c in keep:
        name, x, y, _ = named[c]
        n = name.encode()
        out += c.encode() + bytes([len(n)]) + n + struct.pack(">hh", round(x * 100), round(y * 100))
    shapes = []
    for f in json.loads(ne110)["features"]:
        g = f["geometry"]
        polys = g["coordinates"] if g["type"] == "MultiPolygon" else [g["coordinates"]]
        rings = [r for poly in polys for r in poly]
        shapes.append((code_of(f["properties"]) or "--", rings))
    out += struct.pack(">H", len(shapes))
    points = 0
    for c, rings in shapes:
        out += c.encode() + struct.pack(">H", len(rings))
        for r in rings:
            out += struct.pack(">H", len(r))
            lx = ly = 0
            for x, y in r:
                qx, qy = round(x * 10), round(y * 10)
                out += varint(zigzag(qx - lx)) + varint(zigzag(qy - ly))
                lx, ly = qx, qy
            points += len(r)
    return len(keep), len(shapes), points, bytes(out)


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--from", dest="src", help="directory with the saved source files")
    ap.add_argument("--date", help="the date fetched (default: today, UTC)")
    args = ap.parse_args()
    date = args.date or datetime.datetime.now(datetime.timezone.utc).date().isoformat()

    v4 = ranges(read(args.src, "dbip-country-ipv4.csv"))
    v6 = blocks(ranges(read(args.src, "dbip-country-ipv6.csv")), 64)
    v6 = [(a, b, c) for a, b, c in v6]
    codes = ["ZZ"] + sorted({c for _, _, c in v4 + v6} - {"ZZ"})
    if len(codes) > 255:
        sys.exit("more than 255 countries")
    index = {c: i for i, c in enumerate(codes)}
    n4, t4 = table(v4, index)
    n6, t6 = table(v6, index)
    ips = bytearray(b"HLIP\x01") + bytes([len(date)]) + date.encode()
    ips += bytes([len(codes)]) + "".join(codes).encode() + t4 + t6

    nc, ns, npts, wd = world(
        read(args.src, "ne_110m_admin_0_countries.geojson"),
        read(args.src, "ne_10m_admin_0_countries.geojson"),
        codes,
    )
    ASSETS.mkdir(parents=True, exist_ok=True)
    for name, data in (("ip-countries.bin", ips), ("world.bin", wd)):
        packed = gzip.compress(bytes(data), 9, mtime=0)
        (ASSETS / name).write_bytes(packed)
        print(f"{name}: {len(data)} bytes, {len(packed)} packed")
    print(f"{len(codes) - 1} countries; IPv4 {n4} ranges, IPv6 {n6} ranges; "
          f"{nc} points, {ns} shapes of {npts} points; data of {date}")


if __name__ == "__main__":
    main()
