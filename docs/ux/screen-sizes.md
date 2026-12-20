# Screen sizes: small and large phones, foldables, tablets

What sizes HopLens has to work at, what breaks first, and what to build.
The plan only: the items are in the ROADMAP backlog under **Screen sizes**.

HopLens ships today as a universal iOS app (iPhone and iPad,
`TARGETED_DEVICE_FAMILY = 1,2`, every orientation) and an Android app with no
orientation lock. Its layouts are phone layouts: one column, bottom tabs, a
bottom toolbar on iOS. Tests run at a 390 × 844 viewport (screenshots) and at
375 pt with 200 % text (accessibility, `app/test/accessibility_test.dart`).
On a tablet the same column stretches across the screen.

**Status (v0.47.1).** The size matrix is in the tests
(`app/test/screen_sizes_test.dart`, walks shared with the accessibility
tests in `app/test/tours.dart`): 11 window sizes × every screen with results
× both UIs, and 200 % text at 320 × 568. Everything lays out at every
size with normal text; at 320 with 200 % text it found three rows that ran
past the edge, now fixed: an iOS list row's detail (at most 40 % of the
screen, shortened with "…"), Path MTU's result rows (the value goes under
its label) and DNS records (TTL under the record, not in a column of its
own).

**Since v0.48 (item 2).** A segmented control whose labels do not fit
side by side — measured as each control lays them out, at the user's text
size — becomes a menu button that says the choice (iOS: a pull-down style
button with ⌃⌄; Android: an outlined menu button) and lists the choices in
an action sheet with a check mark by the current one. Android's target
tabs scroll instead of squeezing. Past two navigation-bar actions on a
narrow screen (under 360) or with large text, the last stays (Share, Copy)
and the rest go into More (⋮ on Android, … on iOS). In compact height iOS
shows no large title and the bottom toolbar's button is the medium size;
Bandwidth's option names go above their controls with large text; Android's
action sheets scroll when their choices do not fit.

**Since v0.49 (item 3, first part).** From 600 wide Android shows a
navigation rail instead of the bottom bar; from 840 wide (an iPad on its
side, a 13" iPad, a wide Stage Manager window) iOS shows a sidebar named
HopLens beside the open section, whose root page is then titled Overview,
and pages opened in a section open beside the sidebar. Between 600 and 840
(iPad mini and 11" iPads upright) iOS had the tab bar at the bottom until
v0.70; since then it is at the top, as iPadOS 18 has it: a capsule in the
middle of the navigation bar's row over a section's first page, whose
large title keeps its name (folded away, the bar's middle stays empty), and
gone on the pages opened from it, as iPadOS 26 hides it there. Under 600
the tab bar is at the bottom. The section beside
a rail or a sidebar gets its own window size, so its pages lay out for the
width they have. Lists, forms and notices stay in a column at most 720
wide, centred; the iOS main button at the bottom and the target's tool
picker keep to that width too. Tabs, pages and their state stay when the
window changes between these layouts.

**Since v0.50 (item 3, list–detail).** Where a section is at least 840
wide, History and Tools show their list (320–360 wide, 420 with large text)
beside the run or tool opened from it, as an iPad split view and Material's
list–detail layout do; the row is marked as selected, and the pane says
what to choose until then. The page beside the list has no Back on iOS;
Android Back closes it. Opening another row replaces it, and a measurement
running there keeps on (it is listed on Overview, as after Back). When the
window narrows, the open page becomes a pushed page with Back to the list;
when it widens, it goes back beside the list — the same page, still
measuring. The shell is laid out for the room it gets; where the page
belongs follows the section's width in the window, known before layout.
Still to come: a target's hops beside the selected hop, and on Android
pages opened from Overview still cover the rail.

**Item 4 (resizing and multitasking), checked in v0.50.** Nothing in the
app asks what device it runs on: every layout follows the window (its
width from `MediaQuery`, the room it gets from its layout), so an iPad
window in Stage Manager, Split View or Slide Over, an Android split screen
or desktop window and a ChromeOS window get the layout of their size, and
change it as they are resized. The tests drag a window across the 840 line
frame by frame, and between phone and tablet sizes, with a measurement
running beside the list; it keeps running and keeps its screen. iOS:
`UIRequiresFullScreen` is not set, an iPad supports every orientation, and
the app has one window (`UIApplicationSupportsMultipleScenes` false: a
second HopLens window is not offered). Android: the activity handles size,
layout and density changes itself (`configChanges`), so resizing does not
restart it, and no orientation or aspect-ratio limit is declared.

**Since v0.51 (item 5, keyboard and pointer).** With a hardware keyboard,
⌘R on iOS (Ctrl+R on Android) runs the main action of the page in front —
Start, Run again, Look up — and Esc stops a measurement. The page in front
is the one on screen in the current route: not one under a sheet or a
dialog (Esc closes those), in a hidden tab or tool, or kept running after
Back. Return in a tool's address field already starts it. A secondary
click (a mouse's right button, a two-finger trackpad click) on a hop opens
its actions, and on a saved target its menu, as touch and hold does;
Android's icon buttons name themselves in tooltips and Material controls
show hover. Known limit: iOS shows no pointer hover effects (Flutter's
Cupertino controls have none) — v0.70 added highlights of its own.

**Since v0.75, the shortcuts listed on iPadOS.** iPadOS shows a
keyboard's shortcuts only for commands UIKit knows — in the menu bar since
iPadOS 26, in the overlay shown while ⌘ is held before it — and Flutter
handles keys itself. So `AppDelegate.swift` declares ⌘R and Esc as
`UIKeyCommand`s in a **Measurement** menu (`buildMenu(with:)`); after
every frame `_PrimaryKeys` (`lib/ui/adaptive.dart`) sends the page in
front's action on the `hoplens/keys` channel, the menu names the command
after it ("Check again", "Stop") and enables only the one that applies;
one chosen or pressed comes back to Dart, which runs the page in front's
action. A disabled command (nothing in front, a sheet over the page)
leaves the key to Flutter, so Esc still closes a sheet. Verified in
widget tests and the iOS build, not yet on an iPad (or the iPad app on a
Mac, which shows the same menu bar).

**Item 6 (store), the part without the stores.** The screenshot tests
render tablet sets for the stores: a 13" iPad on its side and a 10"
Android tablet (`docs/screenshots/store/`, [listing](../store/listing.md)).
Uploading them and Play's large-screen checklist are left to the owner of
the store accounts.

**Since v0.53 (item 3, the target).** On a page at least 840 wide (a
target beside the iPad sidebar, an Android tablet), a tapped hop in a
trace, the path monitor or Path MTU opens beside the list instead of in a
sheet: who runs the address (AS, prefix, country, registry, its name) and
what to do with it. Its row is outlined and read as selected; until one is
chosen the panel says what tapping does. The main action stays with the
list. Android's rail is drawn beside the app's navigator, so every page —
a target opened from Overview included — stays beside it; picking another
section closes the pages over the sections, as Back does, and a dialog or
a sheet dims and blocks the rail too. On an iPad (a window 600 wide and
up) the actions of an action sheet open in a popover beside what was
tapped, without Cancel, as Apple's guidelines ask. The review of the
tablet layouts against Apple's and Google's guidelines and the customer
journeys: [tablet-review.md](tablet-review.md).

**Since v0.54 (measurements in sight).** What runs is listed wherever the
user is, not only at the top of Overview: under **Measuring** in the iPad
sidebar (840 and up) and in Android's rail, which widens into an expanded
rail with labels from 1200 dp. A row shows the tool, the host and the
status; a tap brings the measurement to the front where it runs (its
section, its tab on a target) or reopens one left with Back. On a window
at least 808 wide inside the page, Overview becomes a two-column
dashboard: search, this network and quick checks on the left; on the
right a card per measurement with a bar chart of its last 60 values
(round trips, or Mbit/s for a bandwidth test), Stop or Clear, and the
saved and recent targets below. Narrower, Overview keeps its single column
with the Measuring strip at the top — [running.md](../running.md).

## Think in window sizes, not devices

A window is not a device: split screen, Slide Over, iPadOS 26 windows,
Android desktop windowing and ChromeOS give HopLens any size, and it changes
while the app runs. Layout decisions follow Material 3's width classes, which
also map well onto iOS size classes:

| Width class | Width | Where |
|---|---|---|
| Compact | < 600 dp | phones in portrait, Flip and Fold covers, narrow windows (iPad Slide Over, ⅓ split) |
| Medium | 600–839 dp | small tablets and iPad mini in portrait, unfolded book foldables, ½ split on a tablet |
| Expanded | 840–1199 dp | tablets in landscape, iPads in portrait, unfolded foldables in landscape |
| Large | 1200–1599 dp | large tablets in landscape (iPad Pro 13", Galaxy Tab Ultra) |
| Extra-large | ≥ 1600 dp | desktop windows, external displays |

Height matters too: **compact height (< 480 dp) is nearly every phone in
landscape**, where a bottom toolbar, a keyboard and a chart compete for
about 350 dp.

## Phones

| Width (portrait) | Devices |
|---|---|
| **320** | the floor: a 360-dp Android phone at the largest Display size, an iPhone with Display Zoom (a 390-pt iPhone becomes 320 pt), iPad Slide Over |
| **360** | the budget and mid-range Android baseline (Galaxy A, Redmi, Huawei Y9s-class; the exact figure depends on the Display size setting) |
| **375** | iPhone SE (2nd and 3rd gen), iPhone 12/13 mini, larger iPhones with Display Zoom |
| **390–393** | iPhone 12–16 and 16e (390, iPhone 13 Pro among them), Pixel 8/9, Galaxy S base models |
| **402** | iPhone 16 Pro, iPhone 17, iPhone 17 Pro |
| **412** | Pixel Pro, Galaxy Ultra |
| **420** | iPhone Air |
| **430–440** | iPhone Plus and Pro Max (17 Pro Max: 440 × 956) |

In landscape the same phones are 320–440 dp high minus the status bar and,
on iPhones with the Dynamic Island, side insets of about 60 pt.

What breaks first at the small end: rows with a title, a figure and a
button (strip rows, hop rows with RTT and loss), the segmented controls
(Ping | Trace | Monitor | MTU | Ports; protocol and direction in Bandwidth),
navigation bars with three actions (Bandwidth now has IP version, Save and
Share), and anything at 200 % text. At the large end: nothing breaks, but
rows get very wide and charts very short relative to their width.

## Foldables

- **Book foldables** (Galaxy Z Fold, Pixel Fold / Pro Fold): a phone-like
  cover screen (narrow on older Folds) and an inner screen of medium or
  expanded width. Unfolding resizes the window while a measurement runs.
- **Flip phones**: a normal phone when open; the small cover screen runs
  apps only if the user allows it there.
- Tabletop posture (half folded): the fold crosses the window; nothing
  interactive should sit on it.

## Tablets

| Device | Window (pt / dp) |
|---|---|
| iPad mini (8.3") | 744 × 1133 |
| iPad (11") and iPad Air 11" | 820 × 1180 |
| iPad Pro 11" (M4 and later) | 834 × 1210 |
| iPad Air 13" | 1024 × 1366 |
| iPad Pro 13" (M4 and later) | 1032 × 1376 |
| Android 8–9" (Galaxy Tab A) | about 600 × 960 |
| Android 10–11" (Pixel Tablet, Galaxy Tab S FE) | about 800 × 1280 |
| Android 12–14.6" (Galaxy Tab S Ultra) | larger than 1200 wide in landscape |

On both platforms the app gets less than this, and the size changes:

- **iPadOS 26** has freely resizable windows, Stage Manager and the older
  full-screen mode, chosen by the user. `UIRequiresFullScreen` is
  deprecated there (Apple's TN3192), so an iPad app has to work at any
  window size; a scene can only ask for a minimum size.
- **Android 16** ignores orientation, aspect-ratio and resizability limits
  for apps targeting API 36 when the display's smallest width is at least
  600 dp (tablets, unfolded foldables, desktop windowing). HopLens targets
  36 and never limited them, so nothing changes, but it confirms the
  direction: every size, every orientation.
- Split screen and desktop windows on Android tablets and ChromeOS;
  external displays; a Mac with Apple silicon can run the iPad app in a
  resizable window ("Designed for iPad").

Tablets also bring a hardware keyboard and a pointer: Return to start,
⌘/Ctrl shortcuts, hover, and a right click or two-finger click where
phones use touch and hold (the hop menu).

## What to build

1. **A size matrix in the tests.** Widget tests and screenshots at 320,
   360, 375, 402 and 440 wide, phones in landscape (compact height), and
   medium and expanded widths. 200 % text at 320 dp, the hardest case.
   Every screen lays out without overflow and keeps every control
   reachable. A screen resized while a measurement runs (rotation,
   unfolding, a window resized) keeps it running and its results.
2. **Small phones and landscape.** Segmented controls that do not fit
   become a menu or a scrolling row. Navigation-bar actions beyond two go
   into a "More" menu on narrow widths. In landscape, the bottom toolbar
   and charts share compact height: charts get a minimum height, and the
   page scrolls instead of squeezing them.
3. **Large windows (medium and up).**
   - Navigation: a navigation rail on Android, a sidebar or the top tab
     bar of iPadOS on iPad, instead of bottom tabs.
   - List–detail: on a target, hops on one side and the selected hop (or
     the graph and the charts) on the other; History, its list beside the
     opened result; Tools, the list beside the tool.
   - A readable maximum width (about 640–720 dp) for forms, lists and
     notices, so rows do not stretch; charts take the width they get and
     more height.
4. **Resizing and multitasking.** iPad windows, Slide Over, Stage Manager,
   Android split screen and desktop windowing: layouts follow the window,
   not the device. Measurements already keep running across size changes
   (Android handles `screenSize`, `smallestScreenSize` and `screenLayout`
   in the activity; iOS resizes the scene); tests keep that true.
5. **Keyboard and pointer.** Return starts, Esc stops, ⌘R / Ctrl+R runs
   again; hover states; a secondary click opens the hop menu; tooltips for
   icon buttons.
6. **Store.** HopLens supports iPad, so App Store Connect needs iPad
   screenshots (the 13" size) to submit: they come from the screenshot
   tests at an iPad size once the layouts are ready. Google Play: 7" and
   10" tablet screenshots, and the large-screen app quality checklist.
7. **On real devices.** iPhone 13 Pro (390 pt), Huawei Y9s (Android 10,
   about 360 dp), Display Zoom and the largest Display size on both, the
   iPad app on the MacBook (Apple silicon), and in CI the iPad simulator
   and the Pixel Tablet and Pixel Fold emulators beside the phone ones.

## Sources

- Android: [window size classes](https://developer.android.com/develop/adaptive-apps/guides/use-window-size-classes),
  [orientation and resizability in Android 16](https://developer.android.com/develop/adaptive-apps/guides/app-orientation-aspect-ratio-resizability).
- Apple: [TN3192, migrating from `UIRequiresFullScreen`](https://developer.apple.com/documentation/technotes/tn3192-migrating-your-app-from-the-deprecated-uirequiresfullscreen-key),
  WWDC25 "Elevate the design of your iPad app".
- iPhone 17 sizes: [Use Your Loaf](https://useyourloaf.com/blog/iphone-17-screen-sizes/).
