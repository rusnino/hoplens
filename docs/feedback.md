# Bug reports from users

How users can report a problem so that it lands in this repository's
GitHub Issues, with no separate e-mail address.

## Today

About › **Report a problem** opens <https://github.com/rusnino/hoplens/issues>.
The user has to find "New issue" and describe the app version, the phone
and what happened from scratch. There are no issue templates.

## Planned (backlog)

### 1. A prefilled issue (no server, no decision needed)

- An issue form, `.github/ISSUE_TEMPLATE/bug.yml`: what happened, what was
  expected, the tool, the network kind (Wi-Fi / mobile / VPN), app version,
  platform and OS version; a `bug` label. A `config.yml` keeps blank issues
  for developers and links the privacy policy.
- Report a problem opens `…/issues/new?template=bug.yml&…` with the app
  version, platform and OS version already filled in (GitHub prefills an
  issue form's fields from query parameters named after their ids; very
  long URLs are refused, so only short fields).
- On a result's screen (Share menu), **Report a problem with this result**:
  the same form, with the tool and the result's summary line; the JSON
  report copied to the clipboard to paste, if the user wants. Nothing is
  sent until the user reads it and presses Submit on GitHub.
- Issues are public: the form says not to paste addresses or host names
  the user wants to keep private.
- Limit: the user needs a (free) GitHub account. The privacy policy
  changes only in wording: GitHub receives what the user submits, under
  GitHub's policy, as for any link the app opens.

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
