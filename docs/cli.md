# hoplens — the command-line tool

`hoplens` runs the HopLens diagnostics from a terminal on macOS and Linux:
the same Rust core as the app (`core/`), without the app. It is the first
desktop piece of HopLens; the plan for the desktop apps (HopLens on a large
screen in Flutter, a monitoring console) is in [ROADMAP.md](../ROADMAP.md).

## Install

```bash
# macOS and Linux (Homebrew)
brew install rusnino/tap/hoplens
```

On Debian, Ubuntu and their relatives, the `.deb` from the
[GitHub Releases](https://github.com/rusnino/hoplens/releases) (`amd64` or
`arm64`, with a `.sha256` beside it) installs `/usr/bin/hoplens`. It holds
the static build below, so it has no dependencies and installs on old
releases too (Debian 11, Ubuntu 20.04):

```bash
sudo apt install ./hoplens_<version>_amd64.deb     # removal: sudo apt remove hoplens
```

Or download `hoplens-<version>-<target>.tar.gz` from the releases (with a
`.sha256` beside it), unpack it and put `hoplens` on your `PATH`:

| System | Target |
|---|---|
| macOS, Apple silicon | `aarch64-apple-darwin` |
| macOS, Intel | `x86_64-apple-darwin` |
| Linux, x86-64, any distribution (static, musl) | `x86_64-unknown-linux-musl` |
| Linux, ARM64, any distribution (static, musl) | `aarch64-unknown-linux-musl` |
| Linux, x86-64 (glibc 2.35+: Ubuntu 22.04, Debian 12 and newer) | `x86_64-unknown-linux-gnu` |
| Linux, ARM64 (glibc 2.35+) | `aarch64-unknown-linux-gnu` |
| Windows 10 / 11, x86-64 (ARM64 runs it emulated) — a `.zip` with `hoplens.exe` | `x86_64-pc-windows-msvc` |

The static builds use musl's resolver for host names: `/etc/hosts` and the
servers in `/etc/resolv.conf`, without the system's NSS modules (mDNS
`.local` names, LDAP and the like). Homebrew on Linux installs the glibc
build.

The macOS binaries are not signed: installed with Homebrew they run as they
are; downloaded with a browser, clear the quarantine first
(`xattr -d com.apple.quarantine hoplens`).

On Windows, with [Scoop](https://scoop.sh):

```powershell
scoop bucket add rusnino https://github.com/rusnino/scoop-bucket
scoop install hoplens
```

or unpack the `.zip` and put the folder on your `PATH`. The `.exe` is not
signed, so SmartScreen may warn the first time it runs from a downloaded
zip (*More info › Run anyway*); Scoop does not trigger it.

### Shell completion and manual pages

Homebrew and the `.deb` install both: `man hoplens` (and a page per
command, `man hoplens-trace`), and completion of commands, options, DNS
record types and host names in bash, zsh and fish — open a new shell. The
archives carry them in `man/` and `complete/`. Otherwise `hoplens` prints
them itself:

```bash
# bash (needs the bash-completion package)
hoplens completions bash > ~/.local/share/bash-completion/completions/hoplens
# zsh: a directory on $fpath, e.g. ~/.zfunc with fpath=(~/.zfunc $fpath) before compinit
hoplens completions zsh > ~/.zfunc/_hoplens
# fish
hoplens completions fish > ~/.config/fish/completions/hoplens.fish
# the manual without installing it
hoplens man | man -l -            # Linux; on macOS: hoplens man > /tmp/hoplens.1 && man /tmp/hoplens.1
hoplens man --dir ~/.local/share/man/man1   # every page, for man to find
```

PowerShell (Scoop shows this line after installing): add
`hoplens completions powershell | Out-String | Invoke-Expression` to your
`$PROFILE`. Elvish: `hoplens completions elvish`. The scripts and pages come
from the same definitions as `--help`, so they match the version that
printed them.

Windows has no ICMP datagram sockets: `ping`, `trace` and `mtu` (and the
doctor's checks) go through the IP Helper API (`IcmpSendEcho2`), which needs
no administrator rights. Windows picks the probes' identifier, so `trace`
there is a classic ICMP traceroute, not one Paris flow (its header says
"ICMP"), and `mtu` takes the MTU a router reported from Windows' own path
cache. Everything else works as on macOS and Linux: `netinfo` lists
adapters by their names in *Network Connections*, `hosts` reads
`C:\Windows\System32\drivers\etc\hosts`, `doctor` takes the DNS servers
of the adapters and the system proxy from Internet Settings —
[probing.md](probing.md#windows); `sockets` reads the IP Helper tables
([sockets](#sockets)).

From source: `cd core && cargo install --path ../cli` (the CLI is a member
of the Rust workspace in `core/`).

## Commands

```text
hoplens ping <host>      Echo Requests until Ctrl-C, then loss and latency (-c count, -i interval, -t TTL)
hoplens trace <host>     Traceroute report: all hops for -c rounds on one path, like mtr --report
hoplens mtu <host>       Path MTU: the largest unfragmented packet, black holes located
hoplens dns <name> [T]   DNS query (A, AAAA, CNAME, MX, NS, TXT, PTR, SOA, CAA, SRV); -s servers
hoplens whois <query>    WHOIS for a domain, an IP address or AS13335, following referrals
hoplens asn <ip>         Origin AS, prefix, country and registry (Team Cymru)
hoplens myip             Public IPv4 and IPv6 address with their AS (-4 / -6 for one)
hoplens netinfo          Interfaces, addresses and their scope (private, carrier NAT, …)
hoplens ports <host>     TCP connect scan: -p common (default), "22,80,443" or "1-1024"
hoplens sockets [addr]   This computer's TCP and UDP sockets and the process holding each; -l listening, -p port
hoplens tls <host>       TLS: protocol, certificate chain, trust (HTTPS interception), CT, stapled OCSP, times; host:port or URL (https, smtp, ldaps…); STARTTLS on mail, LDAP, FTP, XMPP, database ports
hoplens doctor [host]    Why doesn't it work: every layer in order, the first that breaks named; -r report; --save / --compare a run from when it worked
hoplens check <profile>  A company's services from a profile: names, ports, certificates, clock (docs/profiles.md)
hoplens hosts [names]    What /etc/hosts does: blocks and overrides of DNS; or names: hosts vs resolver vs DNS
hoplens mcp              These diagnostics as MCP tools for AI agents, on stdin/stdout (docs/mcp.md)
hoplens completions <sh> Completion script for bash, zsh, fish, powershell or elvish (--dir: all)
hoplens man              Manual page hoplens(1) on stdout (--dir: every page into a directory)
```

Ctrl-C ends `ping` with its summary, like ping(8) (a request still waiting
for its reply is not counted), and `trace` early with the report of the
rounds it has finished; a second Ctrl-C ends either at once.

Every probing command takes `-4` / `-6` (`--ipv4` / `--ipv6`) to choose the
IP version of a host name (`-6` reaches an IPv4-only host through the network's NAT64, as in the
app) and `-W` for the wait. `hoplens <command> --help` lists all options.

An example (shortened):

```text
$ hoplens trace -c 20 one.one.one.one
hoplens trace to one.one.one.one (1.1.1.1): 20 rounds, Paris flow 45986, target at hop 7
  #  Host                          AS                      Loss%  Sent    Last     Avg    Best   Worst   StDev
  1  router.lan (192.168.1.1)                                0.0    20     1.1     1.3     0.9     2.4     0.3
  2  ???                                                   100.0    20       -       -       -       -       -
  …
```

How `trace` works: every round sends one Echo Request per TTL, all at once,
on one Paris flow, so through per-flow load balancers each hop's statistics
follow one router ([monitor.md](monitor.md); on Windows plain ICMP probes). Several routers at one TTL
are listed under the hop; route changes and a changed path length are
listed under the table. A hop that shows loss while the hops after it do
not is usually a router that rate-limits ICMP, not a problem — judge the
path by the target's loss.

On a terminal, `trace` shows on stderr the round it is probing, then the
lookups of the routers' names and AS. Those wait at most 4 seconds in all
(each query tries Cloudflare's and Google's DNS in turn): what is not back
by then stays empty, and `-n` skips the lookups.

### doctor and hosts

`hoplens doctor` checks interfaces, gateway, internet, DNS, the web (captive
portal, clock), IPv6, path MTU and, given one, a host (`example.com`,
`mail.example.com:993`), and names the first layer that fails with what to
do. `-r` prints a Markdown report to paste into a ticket, `--hide-addresses`
hides this device's public addresses — the layers and the report:
[doctor.md](doctor.md).

`hoplens hosts` reads `/etc/hosts` (`-f` another file) and shows the names
it blocks (pointed at `0.0.0.0` or loopback: ad blockers, parental control,
malware), the names whose DNS it overrides — each compared with public DNS
("differs", "same", "no such name") — conflicting lines (the first wins) and
lines it cannot parse. With names, for each: the hosts file line, what the
system resolver returns and what public DNS says, and which of them decides.
`-n` skips public DNS; more than 20 blocks are counted (`-a` lists them).

### sockets

`hoplens sockets` answers "who holds port 443 here?", "is anything listening
on 5432?" and "which program talks to 10.0.0.5?": this computer's TCP and
UDP sockets with the local and remote address, the TCP state and the process
that holds each (PID and name, on Windows with the services running in it;
`-v` adds the executable's path and, on Linux and macOS, the user). Filters
combine:

| Option | Keeps |
|---|---|
| `ADDRESS` | sockets with this address at either end: an IP address (`10.0.0.5`, `10.0.0.5:443` also sets the port), a network (`10.0.0.0/8`) or a host name (every address the system resolver gives). `10.0.0.5` also matches a dual-stack socket's `::ffff:10.0.0.5` |
| `-p 80,443` | sockets with one of these ports at either end |
| `-l` | listening sockets: TCP in LISTEN, UDP sockets not connected to one peer |
| `-t` / `-u` | TCP / UDP only |
| `-4` / `-6` | IPv4 / IPv6 sockets (`tcp6`, `udp6`; an IPv6 socket carrying IPv4 counts as IPv6) |
| `-P nginx` or `-P 812` | sockets of processes with this PID or a name that contains it (case ignored); on Windows also a service in the process (`-P dnscache`) |

Listening sockets come first, by port, then connections by their remote
end. TIME_WAIT sockets — closed connections the system keeps a minute or
two, held by no process — are counted under the table and listed with `-a`
(always in `--json`). A socket that several processes share (a server
forked into workers) shows the first PID and `+N`.

```text
$ hoplens sockets -l                # Linux, as an ordinary user
Proto  Local           Remote  State    PID  Process
tcp    0.0.0.0:22      *       LISTEN     -  (user root)
tcp    127.0.0.53:53   *       LISTEN     -  (user systemd-resolve)
tcp6   [::1]:631       *       LISTEN     -  (user root)
udp    0.0.0.0:5353    *       -       2876  chrome
tcp    127.0.0.1:5432  *       LISTEN     -  (user postgres)
tcp    127.0.0.1:6463  *       LISTEN  4211  Discord
6 sockets, 6 listening
4 sockets belong to other users' processes, unnamed without root: run with sudo for the full picture.

$ hoplens sockets 10.0.0.5
Proto  Local               Remote         State          PID  Process
tcp    192.168.1.20:50340  10.0.0.5:22    ESTABLISHED  51007  ssh
tcp    192.168.1.20:50112  10.0.0.5:5432  ESTABLISHED  48211  DBeaver
2 sockets, 0 listening

> hoplens sockets -l -p 135,5353      # Windows
Proto  Local         Remote  State    PID  Process
tcp    0.0.0.0:135   *       LISTEN  1044  svchost.exe (RpcEptMapper, RpcSs)
tcp6   [::]:135      *       LISTEN  1044  svchost.exe (RpcEptMapper, RpcSs)
udp    0.0.0.0:5353  *       -       2316  svchost.exe (Dnscache)
udp6   [::]:5353     *       -       2316  svchost.exe (Dnscache)
4 sockets, 4 listening
```

A process that runs services shows them after its name — what an
`svchost.exe` hosts, but also `lsass.exe` or `spoolsv.exe` — three at most
(`and 2 more`), all with `-v`.

It needs no root and never elevates itself; what the system hides from an
ordinary user is said under the table, with `sudo` as the way to the full
picture:

| System | Sockets | Processes |
|---|---|---|
| Linux | all of this network namespace (`/proc/net/tcp`, `tcp6`, `udp`, `udp6`), each with its owner's user | named from `/proc/<pid>/fd` and `comm`/`exe`: only this user's processes without root; others' sockets show their user (`owner_hidden` in JSON) |
| macOS | all, other users' too: the kernel's lists that `netstat` reads (sysctl `net.inet.tcp.pcblist_n`, `net.inet.udp.pcblist_n`), each socket with its owner's user and the process that last used it | this user's processes exactly, from libproc as `lsof` (`proc_pidinfo`, `proc_pidfdinfo`: every process sharing a socket); another user's socket shows the process that last used it (netstat -v's `pid`), unnamed (`owner_hidden`) if that process has exited. Every process named — `proc_name` for this user's, the executable's file name (`proc_pidpath`) for another user's — with its path; PID 0, `kernel_task`, holds the kernel's own sockets (SMB and NFS mounts) |
| Windows | all (`GetExtendedTcpTable`, `GetExtendedUdpTable`) with the owner's PID | every process named (a Toolhelp snapshot); the path where the process may be opened (`QueryFullProcessImageNameW`); the services running in each from the Service Control Manager (`EnumServicesStatusExW`, which any user may call). PID 4, `System`, is the kernel: HTTP.sys (IIS, WinRM, `netsh http show servicestate`) and SMB on 445 |

On macOS without root, a socket another user's processes share (a forked
server and its workers) shows one of them, the last to use it; `sudo` shows
every one. A system daemon's socket names the daemon, not the app it works
for (netstat -v's `epid`: `nsurlsessiond` downloading for an app). Should the kernel's lists not be readable or have a layout
`hoplens` does not know, it falls back to libproc alone: other users'
processes are then counted (`unreadable_processes`) and their sockets
missing. On Windows the services are those of the process: a socket of a
`svchost.exe` that runs several services names them all, not the one that
opened it (`netstat -b` knows that one, as an administrator).

UDP sockets on Windows have no remote end in the table, so all of them count
as listening. Raw and Unix-domain sockets are not listed.

### JSON

`--json` prints one JSON document on stdout instead of text, for scripts.
Each has a `format` key:

| Command | `format` |
|---|---|
| `trace` | `hoplens-monitor/1` — the app's path monitor export ([monitor.md](monitor.md)) plus `host` and `hosts` (reverse name and AS per address) |
| `ping` | `hoplens-ping/1` — `probes` (seq, kind, from, rtt_ms, icmp_code) and `summary` |
| `mtu` | `hoplens-mtu/1` |
| `tls` | `hoplens-tls/1` — `timings_ms`, `version`, `cipher`, `starttls` (protocol, banner), `ocsp` (status, dates), `chain` (subject, issuer, names, dates, key, sha256, scts), `trust` (public, system), `verdict` (id, text) ([tls.md](tls.md)) |
| `doctor` | `hoplens-doctor/1` — `steps` (layer, status, summary, details, advice, elapsed_ms), `facts` and `verdict`; with `--compare` also `baseline` (file, time) and `changes` (what, before, after) ([doctor.md](doctor.md)) |
| `check` | `hoplens-check/1` — `services` (name, host, status, summary, details, advice, addresses, `ports` with status, open, connect_ms and `tls`), `clock` (skew_s, host, source: ldap / http), `verdict` ([profiles.md](profiles.md)) |
| `hosts` | `hoplens-hosts/1` — `entries` (line, address, names, kind: default / block / override, public `dns`), `problems`, `conflicts`, `names` |
| `sockets` | `hoplens-sockets/1` — `filters` (address, addresses, ports, listen, protocol, ip_version, process), `count`, `listening`, `unnamed` (sockets matching the other filters whose process this user may not see), `unreadable_processes` (macOS without the kernel's socket lists: processes whose sockets are missing), `note`, `sockets` (protocol, ip_version, local_address, local_port, remote_address, remote_port, state: LISTEN / SYN_SENT / SYN_RECV / ESTABLISHED / FIN_WAIT1 / FIN_WAIT2 / CLOSE_WAIT / CLOSING / LAST_ACK / TIME_WAIT / CLOSED or null for UDP, listening, `processes` with pid, name, path, services (Windows: the services running in it; empty elsewhere), owner_hidden, uid and user (Linux, macOS)) |
| `dns`, `whois`, `asn`, `myip`, `netinfo`, `ports` | `hoplens-dns/1`, `hoplens-whois/1`, … |

Latencies are in milliseconds, sizes in bytes (IP header included).

### Exit status

0 — done; 1 — the target never answered (`ping`, `trace`, `mtu`), no
public address was found (`myip`), a layer failed (`doctor`), the TLS
check found something (`tls`), a service failed (`check`) or no socket
matched (`sockets`); 2 — an error (message on stderr); 130 — Ctrl-C before
`trace` finished its first round.

## Permissions

`hoplens` needs no root and no setuid, like the app: ICMP goes through
datagram ("ping") sockets and ports through plain `connect()`
([probing.md](probing.md), [scanning.md](scanning.md)).

- **Linux** allows ping sockets only to the groups in
  `net.ipv4.ping_group_range`. Most systemd-based distributions open it to
  everyone; where it is closed, `hoplens` says so and how to open it:
  `sudo sysctl -w net.ipv4.ping_group_range="0 2147483647"` (and a file in
  `/etc/sysctl.d/` to keep it).
- **macOS** needs nothing. Local Network privacy does not apply to tools run
  from Terminal or over SSH; if another app starts `hoplens` (an IDE, a
  launch agent), probes to local devices need that app to have Local
  Network access (System Settings › Privacy & Security › Local Network).
- `sockets` sees what the system shows an ordinary user (other users'
  processes unnamed on Linux; on macOS only the last of several sharing a
  socket) and says so; `sudo hoplens sockets` shows everything
  ([sockets](#sockets)).

What raw sockets would add (TCP SYN traceroute, LLDP/CDP) is not in the CLI
yet; it would be a desktop-only option on top of the core, which stays free
of anything a phone's sandbox forbids.

## Scope

In: the commands above, text and JSON; Homebrew, `.deb` and archives for
macOS and Linux, Scoop and a zip for Windows. Not yet (beyond [doctor.md](doctor.md)'s own list) (backlog in [ROADMAP.md](../ROADMAP.md)): a live
TUI (`ratatui`), traceroute over UDP and all-paths (multipath) traces, LAN
scan, bandwidth tests, winget and AUR packages and `hoplens agent`. For AI agents: `hoplens mcp` ([mcp.md](mcp.md)).

## Releases

The CLI has the version of the whole project (`[workspace.package]` in
`core/Cargo.toml`) and is released with every `vX.Y.Z`: `tag-release`
starts the `cli-release` workflow, which builds the seven targets and the two
`.deb` packages, attaches them to the GitHub Release and writes
`Formula/hoplens.rb` in
[rusnino/homebrew-tap](https://github.com/rusnino/homebrew-tap) and
`bucket/hoplens.json` in
[rusnino/scoop-bucket](https://github.com/rusnino/scoop-bucket) — see
[release.md](release.md).
