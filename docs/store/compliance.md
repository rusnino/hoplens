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

## Findings for HopLens

From a manual review against the playbook's checklists and Flutter notes; the
guard itself has not been run on this repository yet.

| Area | Status |
|---|---|
| iOS privacy manifest (`PrivacyInfo.xcprivacy`) | ⛔ Missing. Apple rejects uploads whose binary uses "required reason" APIs without a declaration. Add `ios/Runner/PrivacyInfo.xcprivacy`: no tracking, no collected data (as in [docs/privacy.md](../privacy.md)), and the required-reason APIs the Rust core and Dart code link — check the iOS build with `nm` (elapsed-time APIs → `NSPrivacyAccessedAPICategorySystemBootTime`, reason `35F9.1`; file timestamps → `NSPrivacyAccessedAPICategoryFileTimestamp`). Flutter's own framework ships its manifest. |
| Export compliance (`ITSAppUsesNonExemptEncryption`) | ⛔ To decide. Without the key every build waits in "Missing Compliance". HopLens implements TLS / QUIC itself (rustls, via xfr, for bandwidth tests), so the "HTTPS through the OS only" exemption does not apply as is; the answer also decides whether France (ANSSI) needs a declaration. Not legal advice — check the App Store Connect questionnaire and the EAR rules for publicly available open-source code. |
| Local Network (iOS 14+) | `NSLocalNetworkUsageDescription` present since v0.3; pre-prompt and "denied" state still to do (README backlog). |
| Android 16 KB memory pages (Play, apps targeting Android 15+) | ✅ `libhoplens_bridge.so` and `libflutter.so` have 16 KB-aligned LOAD segments on arm64-v8a and x86_64 (checked on the v0.5.0 debug APK with `readelf -lW`). |
| Accounts, account deletion, sign-in | Not applicable: no accounts. |
| Purchases, ads, tracking (ATT) | Not applicable: none. |
| Privacy policy, Data safety | [docs/privacy.md](../privacy.md), [data-safety.md](data-safety.md); update them with every new network destination or stored data. |
| Platform guidelines | Apple HIG / Material 3 since v0.4 ([docs/ux/ux-review.md](../ux/ux-review.md) §6). |
| Accessibility | Dynamic Type, chart semantics, VoiceOver / TalkBack pass — README backlog. |
