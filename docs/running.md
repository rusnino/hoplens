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
- Back from a screen whose measurement has ended, or was never started,
  closes it as before; Stop on the screen works as before. A monitor
  session is saved to History when it is paused, stopped from the line or
  its screen is closed.
- At most six screens are kept; past that, the oldest one whose measurement
  ended goes first.
- In the background, iOS suspends the app within seconds and Android
  without a foreground service soon after; the monitor marks the time away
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
Overview tab. Clearing a finished line lets the subtree go (its screen's
`dispose` runs as on Back before). Screens shown without the shell (the
screenshot tests) have no host and close on Back as before.

The sessions stay in the screens' `State` rather than in an app-level
registry: moving the subtree keeps every tool working unchanged.

## Planned (backlog)

### When a measurement ends

- In the app: a notice with the verdict ("Trace to example.com: reached in
  7 hops, no loss"), which opens the result.
- With the app in the background: a **local notification** (HopLens has no
  server, so no push service is involved). It needs the notification
  permission — `UNUserNotificationCenter` on iOS, `POST_NOTIFICATIONS` on
  Android 13+ — asked the first time with an explanation, and a line in the
  privacy policy.
- iOS suspends the app soon after it leaves the screen, so there a
  measurement can only finish in the background within that short time
  (a trace, a 10-second bandwidth test); a longer one waits until the app
  returns and notifies in the app. On Android, the same without a foreground
  service.

### Android foreground service

A foreground service would keep the monitor (and the measurements above)
running with the screen locked. **Plans only: not to be started before the
decision** — Google Play asks for the service type to be justified in Play
Console, and the notification it requires is visible to the user all the
time. iOS has no equivalent for this kind of work.
