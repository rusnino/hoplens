# TLS check (`hoplens tls`, the doctor's HTTPS check)

What a client meets when it opens a TLS connection to a host: the protocol
and cipher it gets, the certificate chain the server sends, whether that
chain is valid for the public web and for this device, the time of each
step and, for a web server, the first byte of the answer. Mail, LDAP, FTP
and PostgreSQL ports that upgrade a plain connection get their STARTTLS
exchange first ([below](#starttls)). The check lives in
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
| the handshake breaks off | | **handshake failed**: reset or closed (a filter or DPI), an alert, no TLS on that port (a plain-text answer is named as such) |

Interceptors are known by the issuer's name even where the system's store
cannot be read: antivirus HTTPS scanning (Kaspersky, ESET, Avast, AVG,
Bitdefender, Norton, McAfee, Sophos, Avira, Dr.Web, Trend Micro),
TLS-inspecting proxies and firewalls (Fortinet, Zscaler, Netskope, Palo
Alto, Cisco Umbrella, Check Point, Forcepoint, Blue Coat, Barracuda,
WatchGuard, Untangle, Cloudflare for Teams, Menlo Security), the Kazakh
"Qaznet" certificate and debugging proxies (mitmproxy, Charles, Fiddler,
Burp). The list is `INTERCEPTORS` in `core/tls/src/lib.rs`.

## What is reported

- **Times**: name lookup (system resolver), TCP connect, the STARTTLS
  exchange, the handshake (first byte sent to last received), and from the
  HTTP request to the answer's first byte. Up to three addresses are tried for the TCP connect.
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
system only, intercepted, invalid, handshake failed, STARTTLS refused,
stripped or failed), 2 when TCP does not connect. `--json` prints
`hoplens-tls/1`.

## STARTTLS

Mail, LDAP, FTP and PostgreSQL ports start in plain text and upgrade the
connection when the client asks (`core/tls/src/starttls.rs`). hoplens plays
that part, then runs the same handshake and checks on the same socket. It
asks only for the upgrade: it does not log in or send mail.

| Protocol | Ports (by default) | Exchange |
|---|---|---|
| SMTP | 25, 587, 2525 | the greeting, `EHLO [own address]`, `STARTTLS` → 220 |
| IMAP | 143 | the greeting, `CAPABILITY` (unless the greeting lists them), `STARTTLS` → OK |
| POP3 | 110 | the greeting, `STLS` → +OK |
| LDAP | 389, 3268 | the StartTLS extended operation (1.3.6.1.4.1.1466.20037) → success |
| FTP | 21 | the greeting, `AUTH TLS` → 234 |
| PostgreSQL | 5432 | `SSLRequest` → `S` |

`--starttls smtp|imap|pop3|ldap|ftp|postgres` asks for one on another port
(SMTP on 2526, IMAP on 1143); `--starttls none` checks TLS from the first
byte on a port of the table. A URL (`https://`) never uses STARTTLS.

```text
$ hoplens tls localhost:25
TLS to localhost:25 (127.0.0.1)
  Times        DNS 0 ms · TCP 0 ms · STARTTLS 1 ms · TLS 8 ms
  STARTTLS     SMTP · mx.hoplens.test ESMTP Postfix (Ubuntu)
  Connection   TLS 1.3 · TLS13_AES_256_GCM_SHA384 · secp384r1
  Certificate  localhost
               valid 2026-12-03 → 2036-11-30, 3636 days left · RSA 2048-bit
               issued by localhost
  Trust        public web (Mozilla roots): no, unknown issuer · this system: no, unknown issuer
Verdict (attention): not trusted: issued by localhost, which neither the public web nor this system trusts (self-signed, a private CA or a captive portal).
```

That is a real run against a local Postfix with its default self-signed
certificate. With TLS turned off in Postfix (`smtpd_tls_security_level =
none`) the same command ends with `Verdict (attention): SMTP without TLS:
the server does not offer STARTTLS (502 5.5.1 Error: command not
implemented).`

The `STARTTLS` line shows who answered in plain text: the mail server
itself, or a filter in front of it. Three verdicts belong to STARTTLS:

- **STARTTLS refused**: the server answered but offers or allows no TLS
  (`502 command not implemented`, `454 TLS not available`, LDAP's
  protocolError, PostgreSQL's `N` when `ssl = off`). Clients that require
  TLS do not connect; the rest send passwords and mail unencrypted.
- **STARTTLS stripped**: the EHLO answer lists `XXXXXXXA` where STARTTLS
  should be, and the command is refused. A firewall's SMTP inspection does
  that: Cisco ASA and FTD overwrite the ESMTP commands their policy does
  not allow with X's; `allow-tls` in the inspection's policy map lets
  STARTTLS through ([Cisco's note](https://www.cisco.com/c/en/us/support/docs/security/email-security-appliance/118550-qa-esa-00.html)).
- **STARTTLS failed**: no greeting, a timeout, or another protocol on the
  port ("not an SMTP server: it said "SSH-2.0-…"").

## In the doctor

- **Web**: after the captive-portal check, a handshake with `www.google.com`,
  whose certificate always comes from a public CA. "System only" or an
  interceptor is a warning ("HTTPS is intercepted"), a certificate the device
  does not trust a failure (browsers will refuse it), a handshake that breaks
  off a warning (a filter or DPI on that site).
- **Host**: a target on a TLS port (443, 465, 563, 636, 853, 990, 993, 995,
  3269, 5061, 8443) gets its certificate checked: valid until when and from
  whom; expiring in 14 days is a warning, invalid a failure. "System only" is
  normal there (a company CA on an internal host) and only noted. On a
  STARTTLS port (25, 587, 2525, 143, 110, 389, 3268, 21, 5432) the upgrade
  comes first: refused or stripped is a warning, a broken exchange a
  failure.

## Not checked

Revocation (OCSP, CRLs), Certificate Transparency, HSTS, which protocols and
ciphers a server accepts besides the one agreed, client certificates, and
STARTTLS for XMPP and MySQL — the backlog in [ROADMAP.md](../ROADMAP.md).
