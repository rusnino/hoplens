# Sharing results, screen on, background

## Share

Ping, Traceroute, Path monitor, Port scan, LAN scan, Bandwidth and Compare
have a **Share** button (top right; in the target screen above the tool). It asks for a
format, then opens the system share sheet:

| Format | What it is | Built by |
|---|---|---|
| Text | Heading, time with UTC offset, facts (the network first), a table aligned like mtr's report (numbers right-aligned), notes | `Report.text()` |
| Image | A light PNG card, 600 points wide at 2× (1200 px), in the platform's typeface; ping adds its latency chart, an all-paths traceroute its Paths graph (as tall as the path), tables stack a hop's address, name and AS in one cell; at most 40 rows | `ReportView`, `renderReportPng` |
| JSON file | `app`, `version`, `tool`, `target`, `time` (ISO 8601 with offset), `network` (`kind`, `vpn`, `asn`, `as_name`, when known), then the tool's own fields; milliseconds as numbers | `Report.jsonText()` |

Code: `app/lib/share/` — `report.dart` (the model and the text / JSON
forms), `report_image.dart` (off-screen rendering: a `RenderView` and
`PipelineOwner` of its own, so nothing on screen changes), `share_report.dart`
(the format sheet and [share_plus](https://pub.dev/packages/share_plus),
BSD-3-Clause). Each screen builds its `Report` from what it shows.

JSON fields per tool:

- `ping`: `address`, `summary` (sent, received, loss and RTT statistics),
  `probes` (n, seq, result, from, rtt_ms), `background`.
- `traceroute`: `address`, `mode` (`single_path` / `all_paths`), `hops` with
  responders or routers, their names and AS, probes or flows; all paths
  also `links` — `from` and `to` (`ttl`, `address`, null for no reply) and
  the number of `flows` between them, as the Paths graph draws them.
- `monitor`: `address`, `interval_s`, `rounds`, `flow` (the session's
  one ICMP identifier), `hops` (mtr's columns plus
  p95), `background`, and `session` — the Rust core's full export
  (`hoplens-monitor/1`, the former "Copy session as JSON").
- `ports`: `address`, counts, `open` (port, service, banner, rtt_ms).
- `lan`: `network`, `interface`, `router`, `hosts`.
- `bandwidth`: `server` (iperf3 / xfr), `protocol`, `direction`, `streams`,
  `duration_s`, `public_server`, `result`, `intervals`.
- `compare` (format `hoplens-compare/1`): `compared_tool`, `headline`,
  `earlier` and `later` (`time`, `network`, `version`, and `result` — that
  run's own JSON fields as above), `sections` (`title`, `note`, `rows` with
  `label`, `earlier`, `later`, `change`: same / better / worse / differs /
  added / gone).

The image and JSON file are written to the app's temporary folder for the
share sheet (share_plus does this). On iPad the sheet is a popover pointing
at the top right of the page, where Share is. On iOS the sheet's **Save
Image** needs `NSPhotoLibraryAddUsageDescription` (add-only); without it the
app would crash there.

## Screen on

Ping, Path monitor and bandwidth tests keep the screen on while they run, so
the phone neither locks nor suspends them: `KeepAwake` in
`app/lib/ui/keep_awake.dart`, a method channel `hoplens/screen` to
`FLAG_KEEP_SCREEN_ON` on Android (`MainActivity.kt`) and the idle timer on
iOS (`AppDelegate.swift`). No permission. Screens hold it through the
`KeepsScreenOn` mixin; it is released on Stop or Pause, on an error and
when the screen closes. A device test checks the platform side.

## Background

Switching apps or pressing the lock button still sends HopLens to the
background. iOS suspends it at once; Android lets it run for a while. When
it comes back after at least 2 s, Ping and Path monitor mark the stretch —
"In the background 15:02–15:04 (2 min 5 s) · no probes" — as a line in the
list and a dashed line in the chart or sparklines, where the app came back.
Bandwidth notes the time under the result, which may be low. Shared reports
include these lines.

## History

Every finished run is kept (`app/lib/history/`): when Ping stops (or its
screen closes while running), when Path monitor pauses, starts a new
session or closes (one entry per session, updated on each save — see
[monitor.md](monitor.md)), when a traceroute or a scan ends or is stopped,
and when a bandwidth test ends. The History tab lists
them by day; a result opens as its report (the same view as the image, with
a wide table scrolling sideways), with Share and Run again.

- **Network.** Each result notes the network it ran on (`RunNetwork` in
  `app/lib/net/run_network.dart`): the kind of the active interface
  (Wi-Fi, Mobile data, Ethernet — the same names as Network info; "via
  VPN" when a tunnel has an address too) and the AS of the public address,
  from the same lookup as Overview. Each tool notes it when its run starts
  (`RecordsNetwork` mixin), so the report and History agree even if the
  phone changes networks before you share; a run saved before the lookup
  answered gets the network added to its entry when known. The lookup is
  cached for 10 minutes per local address, so a monitor's pauses or a
  series of pings ask once. No SSID: it needs location permission on both
  platforms. Rows show "Wi-Fi · KAZTELECOM-AS"; reports (text, image, JSON
  `network` object, History detail) lead with "Network: Wi-Fi · AS9198
  KAZTELECOM-AS, KZ" — the line a provider's support asks about. With runs
  on two or more networks, History offers **Show runs on one network**.
  Results saved before v0.22 have no network.

- **Compare.** A result opens **Compare with another run** when History
  holds another run of the same tool and target (ping, traceroute, Path
  monitor, bandwidth, LAN scan, port scan). With one other run it opens
  straight away; with more, a sheet lists them (time · network · summary).
  The older run is always the left column, "Earlier", the newer "Later";
  each heading shows its time and network, since a different network is
  often the whole answer. The comparison is rebuilt from the stored JSON
  (`app/lib/history/compare.dart`, screen `compare_screen.dart`):
  - Ping: avg, loss, jitter, p95, min, max, sent. Traceroute and monitor:
    the target's avg, loss and hop count, then the route hop by hop. LAN
    scan: devices new and gone. Port scan: ports opened and closed.
    Bandwidth: the result, then the test settings (server, protocol,
    direction, streams), flagged when they differ — two tests with other
    settings are not like for like.
  - A change is marked only past ordinary jitter: loss by 1 point or more,
    latency by 2 ms and 20 % or more, throughput by 10 % or more. The
    later value is bold with an icon — up/down in green or red for better
    or worse, amber arrows for "changed" — and screen readers hear
    "better", "worse", "changed", "new" or "gone": colour is never the
    only sign.
  - A silent hop (`*`) in either run is not a path change; it only means
    that router did not answer this time. The headline names the first hop
    that really changed: "The path changed at hop 3; to the target:
    slower." — or "No real change: within ordinary jitter."
  - At 150 % text and above each row stacks: label, then "earlier → later".
  - **Share** (top right) sends the comparison like any result
    (`comparisonReport` in `compare.dart`). Text: the heading "HopLens
    0.26.0 · Traceroute comparison · example.com", then Earlier and Later
    (each run's time with UTC offset and its network) and Result (the
    headline) as facts; one table with each section's name on its own line
    and its rows indented under it — label, earlier, later, and the change
    as a word (better, worse, changed, new, gone), since text has no
    colour; section notes last. Image: the same table, section names in the
    accent colour, up to 60 rows. JSON: `tool` `compare`, both runs in full
    (see the fields above). The share time is the report's time; each run
    keeps its own.

- Storage: one JSON file per result (`Report.toStored()`: facts, tables,
  notes, the JSON fields, a summary line) in the app's support folder under
  `history/`, plus `index.json` for the list; the last 200. Charts are not
  stored: ping's bars, the bandwidth line and an all-paths trace's Paths
  graph are rebuilt from the JSON.
- Out of backups: Android's backup is off for the app; on iOS the folder is
  marked excluded from backup (`hoplens/files` channel, `AppDelegate.swift`).
- Swipe to delete one, Clear history for all; the privacy policy says what
  is kept.

## Favourites

Targets starred with ☆ stay under the search field on Overview, in the
user's order (`app/lib/home/saved_targets.dart`).

- **Name.** A favourite may carry a name ("Club router" for 192.168.1.1),
  shown in place of the address, with the address under it. Tap a row in
  Edit favourites, or long-press it on Overview › Name… / Rename…. An empty
  name shows the address again; names are cut at 40 characters and dropped
  when the target is unstarred. Opening a favourite always uses its
  address; reports and History show the address, never the name.
- **Order.** **Edit** in the Favourites header (or long-press › Edit
  favourites) opens the editor (`favourites_screen.dart`): drag a row by its
  handle; changes apply at once. A newly starred target goes last.
- **Remove.** Swipe on Overview, the remove button in the editor (the red
  minus on iOS), or Remove from favourites in the name dialog.
- **Screen readers.** Each row in the editor is one element — its name and
  address, double-tap to rename, and Move up / Move down / to the start /
  to the end from the list. On iOS the red minus is left out of VoiceOver so
  the row stays whole; the name dialog's Remove covers it. "Edit" is read as
  "Edit favourites".
- **Storage.** App settings on the phone: the list in `favouriteTargets`,
  the names as one JSON object in `favouriteNames` (unreadable names are
  dropped, the favourites kept). Excluded from Android backup like the rest
  of the settings.
