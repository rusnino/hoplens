# Service profiles (`hoplens check`)

A company's network should offer a handful of services: a domain
controller, mail, a file server, the VPN gateway, an intranet page. IT lists
them once in a profile, a small JSON file handed out with the device (MDM,
GPO, a share or a ticket), and `hoplens check office.json` checks them all
in one run. `hoplens doctor` asks whether the network works at all
([doctor.md](doctor.md)); a profile asks whether this company's services
work from here.

The checks live in `core/doctor` (`hoplens_doctor::profile`), unprivileged
like the rest, so the app can run a profile later. The MCP tool
`service_check` runs one for an AI agent ([mcp.md](mcp.md)).

```text
$ hoplens check office.json
hoplens check · Test office · 4 services · 0.1 s
  FAIL  Mail relay         localhost (127.0.0.1): 25: not trusted: issued by localhost, which neither the public web nor this system trusts (self-signed, a private CA or a captive portal)
                           localhost → 127.0.0.1 (2 ms)
                           25: connected in 0 ms · mx.hoplens.test ESMTP Postfix (Ubuntu)
                           → Clients will refuse this certificate: renew it, fix its names, or install its CA where it is used.
  ok    Website            example.com (172.66.147.243): 443: certificate from sandbox-egress-gateway-production Egress Gateway CA, a CA this system trusts and the public web does not (a company CA, or interception); valid until 2027-01-16; HTTP 200 in 84 ms
  FAIL  Domain controller  dc1.corp.example.invalid: no such name (failed to lookup address information: Name or service not known)
                           → A company's names resolve inside its network only: connect the VPN. Otherwise check the name in the profile.
  ok    Search             www.google.com (142.251.155.119): 443: certificate from sandbox-egress-gateway-production Egress Gateway CA, a CA this system trusts and the public web does not (a company CA, or interception); valid until 2027-01-16
  ok    Clock              in sync with example.com (its web server's Date): +0 s
Verdict: 2 of 4 services fail: Mail relay, Domain controller.
```

That is a real run from a sandbox with a local Postfix (self-signed
certificate) and an egress gateway that re-signs HTTPS — which a profile
treats like a company CA: fine.

## The profile

```json
{
  "format": "hoplens-profile/1",
  "name": "Example Corp office",
  "services": [
    { "name": "Domain controller", "host": "dc1.corp.example.com", "ports": [53, 88, 389, 445, 636] },
    { "name": "Mail", "host": "mail.example.com", "ports": [587, 993] },
    { "name": "File server", "host": "files.corp.example.com", "ports": [445] },
    { "name": "Intranet", "url": "https://intranet.example.com/" },
    { "name": "VPN gateway", "host": "vpn.example.com", "ports": [443] }
  ]
}
```

`hoplens check --example` prints this one to start from.

| Field | |
|---|---|
| `format` | `hoplens-profile/1` (optional; another version is refused) |
| `name`, `description` | the profile's name, shown in the report; a note for people |
| `services` | 1 to 32 services, checked in parallel |
| `services[].name` | required: what the report calls it |
| `services[].host` | a name or an address, with `ports` (1 to 16) |
| `services[].url` | or an `https://` page: its host, its port (443 unless given) and the page asked for; `ports` adds more ports of the same host |
| `services[].tls` | `false` skips TLS on its ports (default `true`) |

Unknown fields are refused, with the field named, so a typo (`port`) does
not go unseen.

## What is checked

- **The name** through the system resolver, as applications resolve it. A
  company name that does not resolve usually means the VPN is not
  connected: a failure, with that advice.
- **Every port** by a TCP connect (up to two addresses, IPv4 first):
  refused (nothing listens, or a firewall rejects) or no answer (a firewall
  drops it, or the host is down) fails the service.
- **TLS** on TLS ports (443, 636, 993, 995, 465, 8443…) and **STARTTLS** on
  25, 587, 143, 110, 389, 3268, 21, 5432 ([tls.md](tls.md#starttls)): a
  certificate from a company CA this device trusts is fine; expiring within
  14 days, refused or stripped STARTTLS are warnings; an untrusted, expired
  or misnamed certificate fails.
- **An `https://` page**: its HTTP status after the handshake. 5xx (the
  application is down) and 404 (a wrong address) are warnings; 401 and 403
  are normal for a page behind a login.
- **The clock**: against the first domain controller with an open LDAP port
  (389, 3268): Active Directory gives its root DSE's `currentTime` to anyone
  without a login. Kerberos refuses tickets past 5 minutes of skew, so
  domain logon, file shares and single sign-on fail: a failure. Without an
  LDAP port, the `Date` header of an `https://` page in the profile; 5
  minutes off there is a warning (that server's clock may be the wrong one).

Exit status: 0 when no service fails (warnings allowed), 1 when one does or
the clock is off against the domain controller, 2 for an error (a profile
that cannot be read). `-v` shows every service's addresses, connection
times and greetings (ones with a problem always show them); `-W` the wait for each
connection and answer (3 s); `--json` prints `hoplens-check/1`.

## Not yet

Plain `http://` pages, which proxy or PAC file applies to each service,
Kerberos itself (a ticket for a service), SMB beyond the port, a profile
fetched from a URL, a Markdown report for a ticket like the doctor's, and
profiles in the app (MDM managed configuration) — the backlog in
[ROADMAP.md](../ROADMAP.md).
