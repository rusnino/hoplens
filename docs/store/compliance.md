# Store compliance review

What the App Store and Google Play check that HopLens has to answer, and what
is already in place. Reviewed on 12 December 2026 (v0.5.0) against
[mjmirza/app-store-compliance](https://github.com/mjmirza/app-store-compliance)
(v2.5.7), a rejection playbook with per-guideline rejection maps, pre-submission
checklists and a static "guard" scanner for native and Flutter projects.

That repository is under the OpenRoots Agent License 2.3, not an OSI license,
so nothing from it is copied into this MIT / Apache-2.0 repository. Use it as
an external tool:

```bash
git clone https://github.com/mjmirza/app-store-compliance ~/app-store-compliance
bash ~/app-store-compliance/agent-os/hooks/app-store-compliance-guard.sh /path/to/hoplens
```

The guard ends with `BLOCKED.`, `CLEAR.` or `NOT CHECKED.` It is a static scan:
store-listing and account settings are checked by hand
([docs/store/listing.md](listing.md), [data-safety.md](data-safety.md)).
Run it before the first submission and after adding a plugin or a permission.

## Guard results

Run on 12 December 2026 against `app/` (v0.5.0): `CLEAR.` — no critical
risk; five high and three medium findings, handled in v0.6.0:

| Finding | Resolution |
|---|---|
| APPLE-5.1.1 / GOOGLE missing privacy policy | About screen links to [docs/privacy.md](../privacy.md); the same URL goes into both consoles ([listing.md](listing.md)). |
| APPLE-EXPORT-COMPLIANCE-MISSING | `ITSAppUsesNonExemptEncryption = YES` in `Info.plist`; questionnaire answers below. |
| APPLE-PRIVACY-NUTRITION-LABELS | `ios/Runner/PrivacyInfo.xcprivacy`: no tracking, no collected data; App Privacy label "Data Not Collected". |
| ANDROID-R8-OPTIMIZATION-MISSING | Flutter already shrinks release builds with R8; now explicit in `build.gradle.kts`. |
| APPLE-2.3-FUTURE-FUNCTIONALITY | A code comment quoting the phrase; reworded. The UI never shows placeholders. |
| APPLE-2.3-AGE-RATING-2026, GOOGLE-12-TESTER-RULE | Store-side tasks: [listing.md](listing.md), [ROADMAP.md](../../ROADMAP.md) backlog. |

The guard also prints upcoming legal deadlines for all apps. Most concern
accounts, purchases, ads, social features or children's data, which HopLens
does not have. The ones that touch every app are in the checklist below.

## Findings for HopLens

From a manual review against the playbook's checklists and Flutter notes,
updated with the guard run above.

| Area | Status |
|---|---|
| iOS privacy manifests (`PrivacyInfo.xcprivacy`) | ✅ Since v0.6, no tracking and no collected data in both. Apple wants a manifest in every bundle whose binary uses a required-reason API: the app's (`ios/Runner/`) declares UserDefaults (CA92.1, the plugins linked into Runner through Swift Package Manager); the Rust bridge framework's (`rust_builder/ios/Resources/`) declares file timestamps (C617.1, from the Rust standard library, app-container files only). The bridge is built with whole-program LTO, so unused library code — which otherwise pulled in disk-space calls — never reaches the app. CI (`.github/scripts/check-privacy-manifest.py`, iOS workflow) lists the required-reason symbols of every binary in the built app and fails when a manifest misses one. |
| Export compliance | ✅ `ITSAppUsesNonExemptEncryption = YES`: HopLens implements standard encryption itself (TLS 1.3 / QUIC via rustls, ChaCha20-Poly1305 for xfr's protected control channel), so the "only Apple's encryption" answer does not apply. App Store Connect: proprietary algorithms — No; standard algorithms beyond Apple's — Yes. Distribution in **France** then needs the French encryption declaration (ANSSI) uploaded to App Store Connect — or leave France out of the first release. Algorithms, libraries and the France steps: [encryption.md](encryption.md). Not legal advice. |
| Local Network (iOS 14+) | ✅ Purpose string since v0.3; since v0.6 a one-time explanation before the first probe to a local address (single "Continue", as HIG and guideline 5.1.1(iv) require) and a plain "access is off" message with a Settings button. Behaviour on a real iPhone still to confirm. |
| Photo library (iOS) | ✅ Since v0.10 `NSPhotoLibraryAddUsageDescription`: the share sheet's Save Image needs it (an app without it crashes there). Add-only; asked only when the user saves a shared result image. |
| Privacy policy | ✅ [docs/privacy.md](../privacy.md), linked from the About screen; set the URL in both consoles. |
| LAN and port scans | ✅ Since v0.8: a one-time notice to scan only networks you own or may test, a reminder on every scan screen, scans only on the user's tap, rate and port limits, no MAC addresses — [docs/scanning.md](../scanning.md). Android 17 (target API 37) will need `ACCESS_LOCAL_NETWORK`. |
| Android 16 KB memory pages (Play, apps targeting Android 15+) | ✅ `libhoplens_bridge.so` and `libflutter.so` have 16 KB-aligned LOAD segments on arm64-v8a and x86_64. CI checks every build since v0.14 (`.github/scripts/check-16kb.py`: LOAD alignment, and 16 KB offsets for libraries stored uncompressed), in the Android build and the release build. |
| R8 shrinking (Play technical quality, February 2027) | ✅ On for release builds. |
| Open-source notices | ✅ Since v0.6.1, About → Open-source licenses: the Rust crates of the network core with their licence texts (cargo-about from `app/rust/Cargo.lock`, `app/tool/rust_licenses.py`; CI fails when stale) and Flutter's licence registry (engine, framework, Dart packages). One MPL-2.0 crate (`option-ext`, via xfr) is used unmodified. |
| Accounts, account deletion, sign-in | Not applicable: no accounts. |
| Purchases, ads, tracking (ATT) | Not applicable: none. |
| Web content | Links open in the system browser, so HopLens is not a web browser (the age-rating question on unrestricted web access stays "No"). |
| Platform guidelines | Apple HIG / Material 3 since v0.4 ([docs/ux/ux-review.md](../ux/ux-review.md) §6). |
| Accessibility | Dynamic Type, chart semantics, VoiceOver / TalkBack pass — [ROADMAP.md](../../ROADMAP.md) backlog. |

## Store-side checklist

Things a code scan cannot see, to do in the consoles before the first release:

- [ ] Privacy policy URL, App Privacy ("Data Not Collected") and Data safety
      forms — [listing.md](listing.md), [data-safety.md](data-safety.md)
- [ ] Age rating questionnaires (Apple's 2026 version, IARC on Play)
- [ ] Export compliance answers; France: file the ANSSI declaration at least
      a month ahead, or leave France out of the first release —
      [encryption.md](encryption.md)
- [ ] Play: trader status declaration (EEA / UK, required from February 2027)
- [ ] Play: closed test with 12 testers for 14 days (new personal accounts)
- [ ] Android developer verification: Play Console registers the package
      `io.github.rusnino.hoplens` and its signing key; until then, APKs from
      GitHub Releases install on certified devices only via `adb` once
      Google's global rollout reaches them (2027)
