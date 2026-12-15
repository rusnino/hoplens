# Data safety / App privacy answers (draft)

Answers for the Google Play "Data safety" form and the App Store "App
Privacy" questionnaire, based on what the code does as of v0.1. Review them
against the current store definitions before submitting — the definitions
change, and this is not legal advice.

## Google Play — Data safety

| Question | Answer | Why |
|---|---|---|
| Does your app collect or share any of the required user data types? | **No** | The developer runs no servers and the app has no analytics or crash SDKs. |
| Is all user data encrypted in transit? | Not applicable (no data collected). Note: diagnostics (ICMP, DNS over UDP/TCP 53, WHOIS on TCP 43) are plaintext protocols by design. | |
| Do you provide a way for users to request that their data be deleted? | Not applicable — nothing is collected. | Since v0.11 recent and favourite targets (since v0.25 with the names you give favourites), since v0.32 saved Bandwidth servers (kind and address, no key), and since v0.15 the History of results (since v0.22 with the network kind and provider AS of each run), stay on the device (removable in the app, excluded from Android backup; History also from iOS backup); data processed only on the device is not "collected". |

Network diagnostics are sent to the hosts the user chooses and to public
infrastructure (DNS resolvers, Team Cymru, WHOIS servers) as part of the
feature the user started. Play treats data sent off-device to a third party
"at the user's direction" for the expected function differently from
collection — confirm this exemption still applies when filling the form.

## Apple — App Privacy

- **Data Not Collected.**
- No tracking (no ATT prompt needed).
- No third-party SDKs.

## Permissions

- Android: `android.permission.INTERNET` — to send the diagnostics.
- Android: `android.permission.ACCESS_NETWORK_STATE` (since v0.16) — reads
  the active network's DNS servers for Lookup › DNS server › This network.
  Normal permission, no prompt; nothing is collected or sent to the
  developer.
- Android: `android.permission.POST_NOTIFICATIONS` (since v0.43) — optional;
  local notifications when a measurement ends in the background, made on the
  phone (no push service, no server). iOS: the same through
  `UNUserNotificationCenter`, asked with the same explanation. Nothing is
  collected or sent to the developer.
- iOS: Local Network (`NSLocalNetworkUsageDescription`) — prompt shown before reaching LAN addresses.
- iOS: Add to Photos (`NSPhotoLibraryAddUsageDescription`, since v0.10) — only
  when the user shares a result image and picks Save Image; add-only access.
- Report a problem (since v0.44) opens a GitHub issue form in the browser,
  prefilled with the app version, OS version and phone model; the user
  reviews it and submits it to GitHub themselves. The app sends nothing.
- Share (since v0.10) sends a result only to the app the user picks in the
  system share sheet, at the user's direction — not collection or sharing by
  the developer.
