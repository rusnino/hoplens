# TLS check (`hoplens tls`, the doctor's HTTPS check)

What a client meets when it opens a TLS connection to a host: the protocol
and cipher it gets, the certificate chain the server sends, whether that
chain is valid for the public web and for this device, the time of each
step and, for a web server, the first byte of the answer. The check lives in
`core/tls` (`hoplens-tls`): plain TCP and rustls (with ring, like the rest of
the tree), so it works inside a phone's sandbox too. `hoplens tls` and the
doctor use it ([cli.md](cli.md), [doctor.md](doctor.md)); so does the MCP
tool `tls_check` ([mcp.md](mcp.md)).

```text
$ hoplens tls example.com
TLS to example.com:443 (172.66.147.243)
  Times        DNS 16 ms · TCP 1 ms · TLS 3 ms · first byte 74 ms
  Connection   TLS 1.3 · TLS13_AES_256_GCM_SHA384 · X25519 · ALPN http/1.1
  HTTP         200 · server cloudflare
  Certificate  example.com
               valid 2026-12-17 → 2027-01-16, 29 days left · RSA 2048-bit
               issued by Egress Gateway SDS Issuing CA (production)
               ← sandbox-egress-gateway-production Egress Gateway CA
  Trust        public web (Mozilla roots): no, unknown issuer · this system: yes
Verdict (attention): valid for this system only: issued by sandbox-egress-gateway-production Egress Gateway CA, a CA installed on this device: a company CA, or HTTPS interception (antivirus, corporate proxy, TLS-inspecting firewall).
```

That run is a real one, from a sandbox whose egress gateway re-signs every
HTTPS connection: example.com's own certificate comes from a public CA, so
"this system only" here is interception.

## Two trust stores

The handshake always completes: hoplens' verifier asks two stores about the
chain, records their answers and accepts, so a bad certificate is reported
instead of stopping the check.

- **The public web**: Mozilla's root store (`webpki-roots`), what browsers
  and most clients accept everywhere.
- **This system**: the device's own store (`rustls-native-certs`): the macOS
  keychains with their trust settings, Windows' certificate store, Linux's CA
  bundle. Phones do not let an app read it; there `system` is `null`.

| Public web | This system | Verdict |
|---|---|---|
| valid | — | **ok**, or **expires soon** within 14 days |
| unknown issuer | valid | **system only**: a CA installed on this device. Normal for a company's internal hosts; for a public site it is interception |
| unknown issuer, issuer named after an interceptor | any | **intercepted** by that product |
| unknown issuer | unknown issuer, or not readable | **untrusted**: self-signed, a private CA not installed here, a captive portal |
| expired / not valid yet / another name / other | — | **expired**, **not valid yet** (or the clock), **wrong name**, **invalid** |
| the handshake breaks off | | **handshake failed**: reset or closed (a filter or DPI), an alert, no TLS on that port |

Interceptors are known by the issuer's name even where the system's store
cannot be read: antivirus HTTPS scanning (Kaspersky, ESET, Avast, AVG,
Bitdefender, Norton, McAfee, Sophos, Avira, Dr.Web, Trend Micro),
TLS-inspecting proxies and firewalls (Fortinet, Zscaler, Netskope, Palo
Alto, Cisco Umbrella, Check Point, Forcepoint, Blue Coat, Barracuda,
WatchGuard, Untangle, Cloudflare for Teams, Menlo Security), the Kazakh
"Qaznet" certificate and debugging proxies (mitmproxy, Charles, Fiddler,
Burp). The list is `INTERCEPTORS` in `core/tls/src/lib.rs`.

## What is reported

- **Times**: name lookup (system resolver), TCP connect, the handshake
  (first byte sent to last received), and from the HTTP request to the
  answer's first byte. Up to three addresses are tried for the TCP connect.
- **Connection**: the TLS version, cipher suite and key exchange group
  agreed with hoplens, and ALPN when HTTP is asked (`http/1.1` is offered).
  ring has no post-quantum key exchange, so a server that would agree
  X25519MLKEM768 with a browser agrees X25519 with hoplens.
- **HTTP** (ports 443 and 8443, or an `https://` URL; `--no-http` skips it):
  `GET path` over HTTP/1.1: the status, the `Server` header and a redirect's
  `Location`.
- **Certificate**: the server's names (subject alternative names), validity,
  days left, key, the issuer chain as sent; `--chain` every certificate with
  its SHA-256.

Exit status: 0 when the verdict is ok, 1 for anything to look at (expiring,
system only, intercepted, invalid, handshake failed), 2 when TCP does not
connect. `--json` prints `hoplens-tls/1`.

## In the doctor

- **Web**: after the captive-portal check, a handshake with `www.google.com`,
  whose certificate always comes from a public CA. "System only" or an
  interceptor is a warning ("HTTPS is intercepted"), a certificate the device
  does not trust a failure (browsers will refuse it), a handshake that breaks
  off a warning (a filter or DPI on that site).
- **Host**: a target on a TLS port (443, 465, 563, 636, 853, 990, 993, 995,
  3269, 5061, 8443) gets its certificate checked: valid until when and from
  whom; expiring in 14 days is a warning, invalid a failure. "System only" is
  normal there (a company CA on an internal host) and only noted.

## Not checked

Revocation (OCSP, CRLs), Certificate Transparency, HSTS, which protocols and
ciphers a server accepts besides the one agreed, client certificates and
STARTTLS (SMTP 587, IMAP 143, LDAP 389, XMPP) — the backlog in
[ROADMAP.md](../ROADMAP.md).
