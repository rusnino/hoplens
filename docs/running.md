# Running measurements

How long a measurement runs, what stops it, and what is planned so that
measurements can keep running while the user looks elsewhere.

## Today

- Probes run in the Rust core on background threads: the UI never waits for
  the network.
- A measurement belongs to the screen it was started on:
  - on a target's screen, switching between Ping, Trace, Monitor, MTU and
    Ports keeps the ones already running;
  - a screen opened on top (a hop › Ping this hop) leaves the one below
    running;
  - on iOS each bottom tab (Overview, History, Tools) keeps its own stack of
    screens, so a monitor started from Overview runs on while the user is in
    Tools. On Android a tool's screen covers the tab bar (Material: one
    stack), so before v0.42 the only way out of it was Back.
- **Back while it runs** (since v0.42) closes the screen, not the
  measurement: Ping, Traceroute, Path monitor, Path MTU, port and LAN scans,
  and the iperf3 / xfr bandwidth tests. The same on a target's screen: the
  tools that were running there go on.
- **Measuring**, at the top of Overview, lists what was left that way: the
  tool and host ("Path monitor · 1.1.1.1"), its status updated every second
  ("Round 34 · target 18 ms, 0% loss", "4 of 10 s · 94.2 Mbit/s") and
  **Stop**. A tap reopens the screen as it was. A measurement that ends
  stays as "Done · …" with its result until it is opened or cleared (✕).
  The Overview tab shows how many still run in a badge ("2 measuring" to
  screen readers).
- **On tablets and wide windows** (since v0.54) the same list is in sight
  from every section: a **Measuring** section in the iPad sidebar (840 pt
  and up) and in Android's expanded rail (1200 dp and up), one row per
  measurement — the ones running where they were started (a tool on a
  target, in Tools) as well as the ones left with Back. The row of the
  measurement on screen is marked. A tap brings it to the front: its
  section, the page it is on, its tab on a target; one left with Back
  reopens. In a rail with more than six, the rest are on Overview. On a
  wide Overview (808 and up inside the page) the list is a dashboard
  column: a card per measurement with its status, a bar chart of the last
  60 values (lost ones in red; Mbit/s for a bandwidth test, read to screen
  readers as a summary), Stop, and Clear once it is done.
- Back from a screen whose measurement has ended, or was never started,
  closes it as before; Stop on the screen works as before. A monitor
  session is saved to History when it is paused, stopped from the line or
  its screen is closed.
- At most six screens are kept; past that, the oldest one whose measurement
  ended goes first.
- In the background, iOS suspends the app within seconds (with about 30
  seconds' grace while a measurement runs, since v0.43) and Android without
  a foreground service soon after; the monitor marks the time away
  in its graphs when the app returns. Ping, Monitor and bandwidth tests keep
  the screen on while they run, also when they were left with Back.
- Measurements share the network: a bandwidth test raises the monitor's
  latency and loss while it runs.

### How it works

Every page pushed with `pushPage` sits in a `LivePage`
(`app/lib/ui/live.dart`). Tool screens mix in `LiveTool` (running, label,
status, stop) and register with the page they are on. When the page is
popped while one of them runs, its whole subtree — the screen's `State`,
its streams and timers — moves under `LiveHost`, an `Offstage` layer in the
app's shell, by a `GlobalKey`: nothing restarts, nothing is copied. The
host keeps it laid out but not painted, hit-tested, focused, read by screen
readers or animated, and keeps its heroes (a FAB) from flying. A tap on
its line in `LiveStrip` moves the subtree back into a new page in the
Overview tab. The tablet lists (`app/lib/home/measuring.dart`) read the
same registry, which also lists tools still on their own page; a tap on
one of those goes to its section, pops the pages above it and asks the
target to show its tab (`RevealTool`). Each tool knows whether it is on
screen (its ticker mode, visibility and current route) and marks its row. Clearing a finished line lets the subtree go (its screen's
`dispose` runs as on Back before). Screens shown without the shell (the
screenshot tests) have no host and close on Back as before.

The sessions stay in the screens' `State` rather than in an app-level
registry: moving the subtree keeps every tool working unchanged.

### When a measurement ends (since v0.43)

A measurement that ends by itself — a trace, an MTU test, a scan or a
bandwidth test finishing, or any of them failing — says so when the user
is not looking at it. Ending it with Stop (on its screen or its line on
Overview) says nothing more.

- **In the app**, for a measurement left with Back: a notice with its result
  — an M3 snackbar with **Open** on Android, a banner from the top on iOS
  that opens it when tapped (swipe up to dismiss) — and VoiceOver / TalkBack
  read it out. Open switches to Overview and shows the measurement's screen.
- **In the background**, for any measurement (left with Back or still on its
  screen): a **local notification** with the tool, host and result
  ("Traceroute · example.com — 93.184.215.14 reached in 7 hops"). A tap
  brings HopLens back and, for one left with Back, opens it. The phone makes
  it itself: HopLens has no server and uses no push service.
- **Permission.** The first time a running measurement is left with Back,
  HopLens asks "Tell you when it ends?" and, on Allow, the system asks
  (`POST_NOTIFICATIONS` on Android 13+, `UNUserNotificationCenter` on iOS;
  Android 12 and older allow them by default). It asks once; About ›
  When a measurement ends shows the answer and allows it later or opens the
  system settings.
- **Time in the background.** iOS suspends an app within seconds of leaving
  the screen. While a measurement runs, HopLens asks iOS for the time it
  gives an app to finish what the user started (`beginBackgroundTask`,
  about 30 seconds), so a trace or a 10-second bandwidth test can end — and
  notify — after the user switches apps; a longer one waits until the app
  returns, and then says so in the app. Android keeps the app running for a
  while without a foreground service and may stop it later.

Code: `app/lib/ui/notify.dart` (channel `hoplens/notify`),
`LiveMeasurements` / `LiveHost` in `app/lib/ui/live.dart` (a tool's
`setState` reports when it starts and ends), `MeasurementNotices.kt` and
`AppDelegate.swift`.

### Workspace (since v0.71)

Tools › Workspace pins up to four hosts and pings each once a second, as
PingPlotter's workspace watches a few targets side by side: on each tile
the name (a favourite's own name), the address, the last round trip, loss,
average and p95 over the last two minutes, and those two minutes as bars,
a lost ping as a red mark. Two tiles a row from 520 points of page (an iPad
or a tablet, also beside the Tools list), one on a phone. A tap opens the
host's Ping. The set stays on the phone for the next time
(`WorkspaceTargets`, [privacy.md](privacy.md)); favourites not yet pinned
are offered under the tiles.

The pings run while the page is open — pausing with **Pause**, ending when
the page closes — rather than as a measurement left running with Back:
four continuous pings in the background would be the foreground-service
question below. Share gives the four as a table, an image or JSON
(`workspace`, with each host's last two minutes).

Code: `app/lib/workspace/`.

## Planned (backlog)

### Android foreground service

A foreground service would keep the monitor (and the measurements above)
running with the screen locked. **Plans only: not to be started before the
decision** — Google Play asks for the service type to be justified in Play
Console, and the notification it requires is visible to the user all the
time. iOS has no equivalent for this kind of work.
