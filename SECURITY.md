# Security policy

## Supported versions

Only the latest release gets fixes: the iOS and Android app and the
`hoplens` command-line tool for macOS, Linux and Windows, which share the
Rust core. A fix ships as a patch release ([docs/release.md](docs/release.md)),
and Homebrew, Scoop and the `.deb` on the release page follow it.

## Reporting a vulnerability

Please do not open a public issue. Report it privately on GitHub:
**Security › Report a vulnerability** in this repository (a GitHub account is
needed). Only the maintainer sees the report, and the fix can be discussed
and prepared there before it is published as an advisory.

Helpful to include:

- the version (About in the app, `hoplens --version` in a terminal) and the
  system;
- what an attacker can do, and from where: a malicious host answering a
  probe, a DNS, WHOIS, TLS or time server, a bandwidth-test server, an AI
  agent calling `hoplens mcp`, or a link opened in the app;
- steps or a proof of concept against your own hosts.

## Scope

- The app and the CLI: parsing of replies from the network (ICMP, DNS,
  WHOIS, iperf3, xfr, NTP, HTTP, TLS and the STARTTLS dialogues of
  `hoplens tls` and `hoplens doctor`), what is kept on the device (history,
  saved targets and servers) and the links the app opens.
- `hoplens mcp`: what an AI agent passes to its tools. They are read-only
  and their arguments are checked before the CLI runs
  ([docs/mcp.md](docs/mcp.md#how-it-works)); a way to make one run
  something else, write a file or reach beyond its time limit is in scope.
- The doctor's report and `--hide-addresses`: an address of this device
  that it should hide but shows.
- The app and the CLI need no root or administrator rights and open no raw
  sockets ([docs/probing.md](docs/probing.md)); a way around the iOS or
  Android sandbox is in scope.
- Vulnerable dependencies: advisories for the shipped crates are checked
  daily and Dependabot watches the rest ([docs/dependencies.md](docs/dependencies.md)).
  A report is still welcome when a vulnerable dependency is reachable in
  HopLens.

Scanning hosts and networks that are not yours with HopLens is out of scope:
use it only where you are allowed to.
