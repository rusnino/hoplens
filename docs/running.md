# Running measurements

How long a measurement runs, what stops it, and what is planned so that
measurements can keep running while the user looks elsewhere.

## Today

- Probes run in the Rust core on background threads: the UI never waits for
  the network.
- A measurement belongs to the screen it was started on and runs as long as
  that screen exists:
  - each bottom tab (Overview, History, Tools) keeps its own stack of
    screens, so a monitor started from Overview keeps running while the user
    is in Tools › LAN scan; both run at once;
  - on a target's screen, switching between Ping, Trace, Monitor, MTU and
    Ports keeps the ones already running;
  - a screen opened on top (a hop › Ping this hop) leaves the one below
    running.
- **Back** closes the screen and ends its measurement (a monitor session is
  saved to History first).
- In the background, iOS suspends the app within seconds and Android
  without a foreground service soon after; the monitor marks the time away
  in its graphs when the app returns. Ping, Monitor and bandwidth tests keep
  the screen on while they run.
- Nothing shows that a measurement is running in another tab: a monitor left
  in Overview's stack is easy to forget.
- Measurements share the network: a bandwidth test raises the monitor's
  latency and loss while it runs.

## Planned (backlog)

### Indicator of running measurements

Every measurement that runs: Ping, Traceroute, Path monitor, Path MTU, port
and LAN scans, and the iperf3 / xfr bandwidth tests.

- A line at the top of Overview per running measurement ("Monitor →
  1.1.1.1 · 12 min", "Bandwidth · xfr · 7 s left"), with a badge on the tab
  the measurement runs in; a tap returns to its screen.
- iOS: a compact line under the navigation bar, as Apple's own apps show a
  call or a timer in progress; Android: the same line, Material styling.
- Screen readers announce a measurement that starts and ends.

### Leave with Back, keep measuring

- Back from a running measurement's screen closes the screen, not the
  measurement; the indicator above stays until it ends or is stopped there.
- Needs the measurements to move out of the screens' `State` into an
  app-level registry of sessions (one per measurement, holding its stream,
  results and History record); a screen shows a session and can reopen it
  from the indicator. Today `dispose` ends it.
- Stop stays where it is (the screen, and the indicator's line).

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
