# HopLens for AI agents (`hoplens mcp`)

`hoplens mcp` serves the command-line tool's diagnostics as
[Model Context Protocol](https://modelcontextprotocol.io) tools on
stdin/stdout, so an agent — Claude Code, Claude Desktop, Hermes or any MCP
client — can run them on this machine and read the results as JSON. It is a
mode of the same binary (`brew install rusnino/tap/hoplens`, the `.deb` or an
archive: [cli.md](cli.md)); nothing else to install.

## Setup

The client starts `hoplens mcp` itself.

Claude Code:

```bash
claude mcp add hoplens -- hoplens mcp
```

Claude Desktop and other clients that keep their servers in JSON:

```json
{
  "mcpServers": {
    "hoplens": { "command": "hoplens", "args": ["mcp"] }
  }
}
```

Any other client: a stdio server with the command `hoplens` and the argument
`mcp` (give the full path, e.g. `/opt/homebrew/bin/hoplens`, if the client
does not search `PATH`).

On Linux, ping, traceroute and path MTU need unprivileged ICMP
(`sysctl net.ipv4.ping_group_range`, as for the CLI). On macOS, the app that
starts the server (Claude Desktop, say) is the one macOS asks for Local
Network access the first time a tool probes an address on the local network:
allow it there.

## Tools

All are read-only (`readOnlyHint`), unprivileged and return the CLI's JSON
(`structuredContent`, and the same as text) — the formats in
[cli.md](cli.md#json). `hoplens wake` is not a tool: it acts on the
network instead of looking at it.

| Tool | Runs | Arguments |
|---|---|---|
| `doctor` | `hoplens doctor`: why doesn't it work, layer by layer; with `baseline`, what changed since a run saved when it worked ([doctor.md](doctor.md#compared-with-when-it-worked)) | `target` (host[:port]), `mtu`, `baseline` (a saved run's path) |
| `ping` | `hoplens ping -c N` | `host`, `count` (1–30, default 4), `ip_version` |
| `traceroute` | `hoplens trace`: every hop for several rounds on one path | `host`, `rounds` (1–30, default 5), `max_hops`, `lookup`, `ip_version` |
| `path_mtu` | `hoplens mtu` | `host`, `ip_version` |
| `dns_lookup` | `hoplens dns` | `name`, `type` (A, AAAA, MX…), `servers` |
| `whois` | `hoplens whois` | `query` (domain, IP, AS number) |
| `asn_lookup` | `hoplens asn` | `ip` |
| `public_ip` | `hoplens myip` | `ip_version` |
| `network_interfaces` | `hoplens netinfo` | — |
| `port_scan` | `hoplens ports`: open, closed and silent ports; open web and TLS ports asked what they are | `host`, `ports` (`common`, `22,80,443`, `1-1024`; at most 4096) |
| `lan_scan` | `hoplens lan`: the devices on a local network this machine is on, what each probably is, the router, the IPv6 neighbours ([scanning.md](scanning.md#lan-scan)) | `network` (IPv4, at most a /22) or `interface`, `ipv6` |
| `tls_check` | `hoplens tls`: protocol, certificate chain, public and system trust (HTTPS interception), times, Certificate Transparency and a stapled OCSP answer with their signatures checked; STARTTLS on mail, LDAP, FTP, XMPP, PostgreSQL and MySQL ports; on request the versions, cipher suites and key exchange groups accepted and the CA's word on revocation ([tls.md](tls.md)) | `host` (host[:port] or a URL: `https://`, `smtp://`, `ldaps://`, `postgres://`…), `sni`, `http`, `starttls` (auto, none, smtp, imap, pop3, ldap, ftp, postgres, xmpp, mysql), `versions`, `revocation`, `ip_version` |
| `service_check` | `hoplens check`: a company's services from a profile file — names, ports, certificates, the clock against the domain controller ([profiles.md](profiles.md)) | `profile` (the file's path) |
| `hosts_file` | `hoplens hosts` | `names` (at most 20) |
| `local_sockets` | `hoplens sockets`: this machine's TCP and UDP sockets and the process holding each — what listens on a port, which program talks to an address ([cli.md](cli.md#sockets)). Without root, other users' processes stay unnamed (Linux) or their sockets missing (macOS), and `note` says so | `address` (IP, IP:port, network or host name), `ports` (at most 20), `listening`, `protocol` (tcp, udp), `ip_version`, `process` (PID or name) |

A call that a target does not answer (100 % loss, a failing doctor layer) or
that no socket matches is a result, not an error. Errors of the command (a
name that does not resolve, no permission for ICMP) come back as a tool
error with the CLI's message, so the model can react.

## How it works

Each call runs this same program as a child, `hoplens --json <command> …`:
the tools and the CLI can never disagree, a call is isolated from the
server, and it has a time limit (ping: its count plus 15 s; traceroute: two
seconds a round plus 30 s; doctor and port scans: 2 minutes). Calls run in
parallel. A client that gives up sends `notifications/cancelled`, and the
child is ended at once.

Arguments are checked before anything runs: a host is one word without
control characters that does not start with `-`, numbers stay in their
ranges, DNS servers are IP addresses, record types and port lists come from
a fixed set, a process name goes as one `--process=…` argument. Positional arguments are passed after `--`, so a value can
never become an option.

## Protocol versions

Both generations of MCP are served on the same stdio connection:

- the stateless revision **2026-07-28**: `server/discover` (supported
  versions, capabilities, instructions, cache hints), the protocol version
  in every request's `_meta`, `resultType` and the server's identity in every
  result; an unknown version gets `UnsupportedProtocolVersionError` (-32022)
  with the supported list;
- the revisions with the `initialize` handshake — **2025-11-25**,
  **2025-06-18**, **2025-03-26** and **2024-11-05** — which most clients
  still speak; `structuredContent` from 2025-06-18 on.

Checked with the official Python SDK (`mcp` 2.3) in both modes, and in
`cli/tests/mcp.rs` against the binary. Not served: resources, prompts,
logging, sampling, the HTTP transport (a stdio server is all a local agent
needs).
