# Bug reports from users

How users can report a problem so that it lands in this repository's
GitHub Issues, with no separate e-mail address.

## Today (since v0.44)

- **About › Report a problem** and, on any result, **Share › Report a
  problem** open the repository's bug form
  ([`.github/ISSUE_TEMPLATE/bug.yml`](../.github/ISSUE_TEMPLATE/bug.yml)) in
  the browser, after a short explanation (public reports, a GitHub account
  needed). GitHub fills the form's fields from the link, by their ids:
  `version` (HopLens), `system` ("Android 15 (API 35)", "iOS 27.1") and
  `device` (the model: "HUAWEI STK-L21", "iPhone14,2"), and from a result
  `tool` and a title ("Ping: ").
- From a result, the result is copied to the clipboard as text (the same as
  Share › Text) to paste under **Result**, which GitHub shows as a code
  block. The user sees and edits everything before pressing Submit;
  nothing is sent until then.
- The form asks for what happened (required), what was expected and the
  network kind, and labels the issue `bug`. Issues are public: the form and
  the app say to leave out addresses and names to keep private.
- The model and system come from the `hoplens/app` channel
  (`MainActivity.kt`: `Build`; `AppDelegate.swift`: `UIDevice` and
  `uname`'s machine name). They name the model, not the device.
- `app/test/issue_form_test.dart` checks that every field the app fills in
  exists in the form.
- Limit: a free GitHub account is needed.

## Planned (backlog)

### 2. Without a GitHub account (needs a decision)

GitHub has no way for someone without an account to open an issue, and no
"e-mail to issue" for public repositories. Reports from users without an
account need something in between that opens the issue for them:

- an in-app form that posts the report to a small relay the developer runs,
  for example a Cloudflare Worker on the developer's domain, which creates
  the issue through the GitHub API with a fine-grained token (Issues: write,
  this repository only) kept as a Worker secret — never in the app;
- rate limits and size limits in the relay against spam, and a label
  (`from-app`) to triage them;
- **what changes:** the app would then send data to a server run by the
  developer, so the privacy policy ("sends no data to the developer"), the
  App Store privacy label and the Play data-safety form must say that a
  report the user writes is collected (user content, not linked to them, not
  used for tracking); the relay's logs must not keep IP addresses.

Other channels that need no server: Google Play and App Store reviews, and
TestFlight feedback (lands in App Store Connect, not GitHub).
