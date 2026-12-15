# Accessibility

What the app does for large text, screen readers and touch, and how it is
tested. Platform rules: Apple's Human Interface Guidelines on iOS, Material
Design 3 and Android's accessibility guidance on Android
([ux/ux-review.md](ux/ux-review.md) §6).

## Large text

- Every screen lays out at **200 %** text (iOS Dynamic Type, Android Font
  size) on a 375-pt screen (iPhone SE) without clipping or overflow, with
  results on screen — traces, scans, charts, verdicts, History, About.
- At 150 % and above (`largeText()` in `lib/ui/adaptive.dart`), rows that put
  figures beside a name stack them under it (traceroute hops: address, then
  delay and loss).
- The iOS bottom action button wraps its label instead of overflowing.

## Screen readers (VoiceOver, TalkBack)

- **Charts are described**: latency chart (Ping), each hop's history (Path
  monitor), throughput (Bandwidth), the Paths graph of an all-paths
  trace ("Hop 4: 2 routers, … The paths meet again at hop 5, …") — "Latency
  chart: 42 probes, from 11 to 24 ms, latest 12, 2 lost" (`describeSeries`, `ChartSemantics` in
  `lib/ui/chart_semantics.dart`).
- **Verdicts are read as one** and start with their severity: "Warning. Loss
  starts at hop 5 …" (`VerdictCard`).
- **Icon buttons have names** (Share, Refresh, About, pivots such as "Look up
  ns1.example.net"); on iOS the name sits on the button node itself.
- **Lists you reorder** (Edit favourites) offer Move up / Move down / to
  the start / to the end on each row instead of a drag. Each row stays one
  element: on iOS that means no second button in it (the red minus is
  visual only; the name dialog has Remove), because Flutter does not merge
  a row's own custom actions with the list's and would leave the moves on
  an unlabelled parent — docs/sharing.md § Favourites.
- The iOS Back button shows the previous screen's title (HopLens, History,
  Tools), as iOS apps do.
- **Long-press is never the only way**: touching and holding a hop opens a
  context menu with its AS on iOS (`HopMenu`), the hop actions on Android;
  a tap opens the same actions as a sheet, which is what a screen reader's
  double tap does. Since v0.47 the same goes for the routers of an All
  paths trace (its list, and each router's cell in the Paths graph) and
  Path MTU's hops (the black-hole list, "Reported by"); there the preview
  looks the router up as it opens. The graph's cells are left out of
  screen readers, which read the graph as one description and reach the
  routers from the list. Pull to refresh likewise keeps its Refresh button.

## Touch targets and contrast

- Android: every tap target is at least 48 × 48 dp and text meets WCAG AA
  contrast (Flutter's `androidTapTargetGuideline`, `textContrastGuideline`).
  The DNS record-type chips use the standard density for this.
- iOS: a finished trace and Network info end with a notification haptic
  (success, warning or error, by the verdict's severity); the verdict card
  says the same in words. Android keeps haptics to touches.
- iOS: Apple's own controls (sliding segmented control, the text field's
  clear button) and colours (section headers, inactive tabs) follow the HIG
  and are left as they are; the result line under each tool uses the full
  label colour for contrast.

## Tests

`app/test/accessibility_test.dart`, run with the widget tests on both UIs:

- 200 % text on a 375-pt screen, every tool run to a result, Overview,
  History and the target screen — a layout overflow fails the test;
- no tappable node without a name (both platforms), plus Flutter's tap
  target and contrast guidelines on Android;
- the chart descriptions and the verdict wording.

A new screen goes into these lists.

## Known limits

- Not yet tried with VoiceOver or TalkBack on a physical phone (backlog).
- Flutter's Cupertino Back button keeps its "Back" label on a child node of
  the button; VoiceOver reads it, but strict checkers may report the button.
- Share images and report text have no extra descriptions: they are the
  same words as the screen.
- App Store Accessibility Nutrition Labels (VoiceOver, Larger Text,
  Sufficient Contrast): declare them after the pass on a physical phone.
