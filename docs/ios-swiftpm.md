# iOS: the Rust bridge and Swift Package Manager

Status: **decided — option B, wait for upstream** (15 December 2026). iOS
builds keep linking the Rust bridge through CocoaPods; the warning stays.
Option A below is kept as the plan for when upstream support lands or
Flutter turns the fallback into an error.

## Where things stand

- Flutter (3.44+) manages iOS plugins with Swift Package Manager by
  default. Every plugin HopLens uses supports it except our own
  `hoplens_bridge` (`app/rust_builder`, the flutter_rust_bridge / cargokit
  plugin), so Flutter falls back to CocoaPods for it and warns on every
  build: "The following plugins do not support Swift Package Manager for
  ios: hoplens_bridge. This will become an error in a future version of
  Flutter."
- CocoaPods is in maintenance mode and its registry became read-only on
  2 December 2026. Our podspec is local (`app/rust_builder/ios`), so the
  build keeps working today; Flutter says turning SwiftPM off will not be
  allowed in the future.
- cargokit builds the Rust library from the podspec's script phase
  (`build_pod.sh`), automatically, on every Xcode build. Neither cargokit
  nor flutter_rust_bridge (2.13) offers a SwiftPM route yet.
- flutter_rust_bridge loads the library on iOS by opening
  `hoplens_bridge.framework/hoplens_bridge` (after `rust_builder.framework`):
  any dynamic framework of that name works, with no Dart change.

## Option A — migrate now: a prebuilt XCFramework

What plugins with Rust inside do today (e.g. flutter_vodozemac): SwiftPM
cannot run cargo, so the library is built beforehand and SwiftPM takes it
as a binary.

1. `app/tool/build_ios_xcframework.sh` (macOS): `cargo build --release` of
   the bridge crate (already `cdylib`) for `aarch64-apple-ios`,
   `aarch64-apple-ios-sim` and `x86_64-apple-ios`; the two simulator
   slices joined with `lipo`; each dylib wrapped as
   `hoplens_bridge.framework` (Info.plist, install name
   `@rpath/hoplens_bridge.framework/hoplens_bridge`, the privacy manifest
   inside); then `xcodebuild -create-xcframework` into
   `app/rust_builder/ios/hoplens_bridge/Frameworks/` (ignored by git).
2. `app/rust_builder/ios/hoplens_bridge/Package.swift`: a `binaryTarget`
   for the XCFramework and a small source target (Flutter needs
   `Sources/hoplens_bridge`). A dynamic framework is embedded in the app
   and loaded by name, so the `-force_load` the podspec needs for the
   static library does not apply.
3. The podspec stays, for projects on CocoaPods (Flutter asks plugins to
   support both for now).
4. CI: the script before `flutter build ios` in `ios.yml` (build and
   simulator device tests) and in `release.yml` (signed build);
   `check-privacy-manifest.py` and the symbol check pointed at the new
   framework.

Cost: **on the Mac, the script has to run before `flutter run` on iOS
whenever the Rust code changed** (cargokit does this by itself today);
a stale XCFramework means an app with old Rust code. `release.yml` changes
and can only be checked by running it (signing secrets). Several CI rounds
on macOS runners, which were scarce this month.

## Option B — wait for upstream

Keep CocoaPods for this one plugin until cargokit / flutter_rust_bridge
ship SwiftPM support (or Flutter makes the fallback an error). Nothing
changes for the daily workflow; the warning stays. Watch the
flutter_rust_bridge and cargokit releases in the monthly dependency
update (docs/dependencies.md).

## Decision

B (Ruslan, 15 December 2026): no extra build step on the Mac for now.
Revisit when:

- cargokit or flutter_rust_bridge ship SwiftPM support — checked at each
  monthly dependency update (docs/dependencies.md, step 4);
- a Flutter release makes the CocoaPods fallback an error, or the iOS
  build log's warning changes — then A (or upstream's route) becomes
  urgent.

A migration goes on a branch with a pull request first, so the iOS
workflow can prove it on macOS runners before main depends on it.
