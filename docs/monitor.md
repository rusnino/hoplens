# Path monitor

Continuous, PingPlotter-style monitoring of every hop toward a target
(`core/monitor`, screen *Path monitor*).

## How a round works

- Every round sends **one Echo Request per TTL, all in parallel**, so a round
  takes at most one timeout (1 s) however long the path is.
- **One path through load balancers.** All probes of a session belong to
  one Paris flow: one ICMP socket, opened at the first round and kept until
  the session ends, sends every probe with the same identifier and the same
  checksum, setting the TTL before each send (`PathFlow` in
  `core/probe/src/flow.rs`, docs/probing.md). Routers that balance per flow
  (ECMP) then send every probe, at every hop and in every round, the same
  way, so each hop's graph follows one router. Before v0.27 each probe had
  its own checksum: through a load balancer the rounds alternated between
  its paths, and a hop's graph mixed two routers with false route changes
  (reproduced in the netns topology: hop 2 seen as both r2 and r2b, 2
  false route changes in 12 rounds). The flow id is random per session (32768–60999),
  so **New session** may take another of the balanced paths; the screen and
  the shared report name it ("flow 41231").
- Round 1 probes TTL 1…30. From then on only TTL 1…*n* is probed, where *n* is
  the hop at which the target answered. If the target stops answering, the
  next round looks up to 30 hops again, in case the path got longer.
- Each hop keeps loss, min/avg/max, jitter, p50/p95/p99 (`core/stats`) and a
  300-round history; the screen draws the last 60 rounds.
- Rounds start every 1, 2 or 5 s (chosen on screen, also while running); a
  slow round just delays the next one.

## Pause, Resume, New session

- **Pause** stops the rounds and keeps the session: its statistics, history
  and route events. **Resume** continues it; the pause shows as a line
  ("Paused 15:02–15:04 (2 min 5 s)") and a dashed mark in every sparkline,
  like time in the background.
- **New session** (under the status line while paused) starts counting
  over. Typing another host while paused turns Resume into **Start**, which
  is a new session too.
- History: the session is saved when it pauses, when a new one starts and
  when the screen closes. It keeps its start time as its History time, so a
  later save of the same session replaces the entry instead of adding one.

## Chart

- Rows line up on one **time axis** under the hops: clock times of the
  oldest, middle and newest round on the chart, from when each round
  actually ended (rounds are uneven after a pause or an interval change).
  Bars fill from the left; a hop first seen later starts later.
- **Shared scale** (default) puts every hop on one latency scale, so hops
  compare at a glance; **Scale per hop** gives each its own, so the jitter
  of a 1–2 ms Wi-Fi hop shows. The top of each row's scale is on its right
  ("50 ms"); the choice is kept in app settings.
- A lost round is a red **×** under the bars; for a hop that only rate
  limits or never answers it is a grey dash, so normal ICMP filtering does
  not look like an outage.

Routers rate-limit the ICMP errors they generate. A hop that shows loss while
the hops after it do not is usually such a router, not a real problem —
judge the path by the target's loss.

## Route events

- `route_change`: a different address answered at a TTL than in the previous
  round. With one flow per session this is a real route change, or a
  router that balances per packet rather than per flow.
- `path_length`: the target is now reached at a different hop count.

## Verdict

A card above the hops says what the numbers mean, read the way engineers
read mtr (`app/lib/net/path_verdict.dart`, `judgePath`). The traceroute
shows the same card when a single-path trace finishes.

- **Loss counts only if it reaches the target.** A router that drops some
  of its own ICMP replies while the hops after it lose nothing is rate
  limiting what it sends to us, not dropping traffic through it: its loss
  is shown in grey with "ICMP limit". A hop that never answers is "silent",
  not lossy.
- **Where loss starts**: the first hop from which every answering hop up to
  the target loses at least half as much as the target. Earlier lossy hops
  are rate limiting. Loss only at the target means the target itself, or
  the last link.
- **Severity**: under 1% at the target is noise (green), up to 5% a
  warning, more a problem. Below 10 probes to the target (a traceroute
  sends 3 per hop) loss is only a hint, and the card says to use the
  monitor.
- **Where the delay is added**: the latency floor from each hop onwards
  (the lowest average from there to the target; a router slow to answer
  ICMP cannot lower it). A step of at least 30 ms and 40% of the target's
  latency is named — usually a long link.
- **Target not answering**: the last hop that answers, and that a port scan
  can still reach services behind an ICMP filter.

Shared reports carry the verdict in their facts, notes and JSON
(`verdict`: severity, headline, detail, rate-limited hops).

## Platform notes

- Runs while the screen is open, and since v0.42 also after Back: the
  session goes on, listed under **Measuring** at the top of Overview with its
  round and the target's latency and loss; a tap reopens it, Stop pauses and
  saves it. iOS suspends apps in the background. Planned: a notice when a
  measurement ends and (waiting for a decision) an Android foreground
  service — [running.md](running.md).
- One ICMP socket per session (before v0.27, up to 30 per round).

## JSON export (`hoplens-monitor/1`)

Share → JSON file carries the report's fields (hops, verdict, `background`
and `paused` stretches) and, under `session`, the whole session as the Rust
core exports it:

```json
{
  "format": "hoplens-monitor/1",
  "target": "1.1.1.1",
  "flow": 41231,
  "rounds": 48,
  "target_ttl": 7,
  "hops": [
    {
      "ttl": 1,
      "address": "192.168.1.1",
      "addresses": ["192.168.1.1"],
      "sent": 48, "received": 48, "loss_pct": 0.0,
      "min_ms": 0.9, "avg_ms": 1.3, "max_ms": 2.1,
      "stddev_ms": 0.2, "jitter_ms": 0.3,
      "p50_ms": 1.3, "p95_ms": 1.8, "p99_ms": 2.0,
      "history_ms": [1.2, 1.4, null, 1.3]
    }
  ],
  "events": [
    { "kind": "route_change", "round": 12, "ttl": 4, "from": "198.51.100.17", "to": "198.51.100.21" }
  ]
}
```

`flow` (since v0.27) is the ICMP identifier every probe carried: the
session's random flow id, or on Linux and Android the one the kernel chose
if binding that id failed (the socket is kept, so it never changes within a
session); `null` from `hoplens trace` on Windows, where the system picks the
identifier and there is no flow ([probing.md](probing.md#windows)).
`addresses` lists every responder seen at that TTL, most recent first;
`history_ms` is oldest first, `null` = no answer in that round. Statistics
follow the same definitions as `ttl` (loss, Welford standard deviation,
percentiles over the last 256 samples), but the file layout is HopLens' own.
