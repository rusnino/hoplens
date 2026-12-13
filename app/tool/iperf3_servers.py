#!/usr/bin/env python3
"""Refresh app/assets/iperf3/servers.json, the public iperf3 servers offered
on the Bandwidth screen, from the Public iPerf3 Serverlist
(https://github.com/R0GGER/public-iperf3-servers, MIT License, Copyright (c)
2022 R0GGER). Its export lists only servers that passed its checks (uptime
probed every 15 minutes, removed below 90 % over 30 days) and is refreshed
hourly.

    python3 app/tool/iperf3_servers.py                 # download and rewrite
    python3 app/tool/iperf3_servers.py --from FILE     # from a saved export

It prints the hosts added (+) and removed (-), and leaves the file (and its
date) alone when the servers did not change. The weekly dependency task runs
it (docs/dependencies.md).

The app never contacts the list's website: it ships this snapshot.
"""
import argparse
import datetime
import json
import pathlib
import re
import sys
import urllib.request

EXPORT = "https://export.iperf3serverlist.net/listed_iperf3_servers.json"
SOURCE = "https://github.com/R0GGER/public-iperf3-servers"
ASSET = pathlib.Path(__file__).resolve().parents[1] / "assets" / "iperf3" / "servers.json"
HOST = re.compile(r"^[A-Za-z0-9.\-:]+$")


def normalise(entry):
    """One export row → the app's shape, or None when unusable."""
    host = str(entry.get("IP/HOST", "")).strip()
    if not host or not HOST.match(host):
        return None
    ports = str(entry.get("PORT", "")).strip() or "5201"
    m = re.fullmatch(r"(\d+)(?:\s*-\s*(\d+))?", ports)
    if not m:
        return None
    first = int(m.group(1))
    last = int(m.group(2) or first)
    if not (0 < first <= last <= 65535):
        return None
    options = {o.strip() for o in str(entry.get("OPTIONS", "")).split(",")}
    speed = str(entry.get("GB/S", "")).strip().lower().replace(" ", "")
    out = {
        "host": host,
        "ports": [first, last],
        "reverse": "-R" in options,
        "udp": "-u" in options,
        "ipv6": "-6" in options,
        "continent": str(entry.get("CONTINENT", "")).strip(),
        "country": str(entry.get("COUNTRY", "")).strip().upper()[:2],
        "city": str(entry.get("SITE", "")).strip(),
        "provider": str(entry.get("PROVIDER", "")).strip(),
    }
    if re.fullmatch(r"(\d+x)?\d+(\.\d+)?", speed):
        out["gbps"] = speed
    return out


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--from", dest="source", help="a saved export instead of downloading")
    args = ap.parse_args()
    if args.source:
        rows = json.loads(pathlib.Path(args.source).read_text(encoding="utf-8"))
    else:
        req = urllib.request.Request(EXPORT, headers={"User-Agent": "HopLens server-list refresh"})
        with urllib.request.urlopen(req, timeout=30) as r:
            rows = json.load(r)
    servers = [s for s in map(normalise, rows) if s]
    seen = set()
    servers = [s for s in servers if not (s["host"] in seen or seen.add(s["host"]))]
    servers.sort(key=lambda s: (s["continent"], s["country"], s["city"], s["host"]))
    if len(servers) < 20:
        sys.exit(f"only {len(servers)} usable servers; not replacing the snapshot")
    if ASSET.exists():
        old = json.loads(ASSET.read_text(encoding="utf-8")).get("servers", [])
        if old == servers:
            print(f"unchanged: {len(servers)} servers")
            return
        before = {s["host"] for s in old}
        after = {s["host"] for s in servers}
        for host in sorted(after - before):
            print(f"+ {host}")
        for host in sorted(before - after):
            print(f"- {host}")
    doc = {
        "source": SOURCE,
        "export": EXPORT,
        "license": "MIT License, Copyright (c) 2022 R0GGER",
        "fetched": datetime.datetime.now(datetime.timezone.utc).strftime("%Y-%m-%d"),
        "servers": servers,
    }
    ASSET.parent.mkdir(parents=True, exist_ok=True)
    ASSET.write_text(json.dumps(doc, ensure_ascii=False, indent=1) + "\n", encoding="utf-8")
    print(f"{ASSET.relative_to(ASSET.parents[2])}: {len(servers)} servers")


if __name__ == "__main__":
    main()
