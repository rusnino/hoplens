# TLS check (`hoplens tls`, the doctor's HTTPS check)

What a client meets when it opens a TLS connection to a host: the protocol
and cipher it gets, the certificate chain the server sends, whether that
chain is valid for the public web and for this device, the time of each
step and, for a web server, the first byte of the answer. Mail, LDAP, FTP,
XMPP, PostgreSQL and MySQL ports that upgrade a plain connection get their
STARTTLS exchange first ([below](#starttls)); a URL's scheme can say which
([targets](#targets)). The check lives in
`core/tls` (`hoplens-tls`): plain TCP and rustls (with ring, like the rest of
the tree), so it works inside a phone's sandbox too. `hoplens tls` and the
doctor use it ([cli.md](cli.md), [doctor.md](doctor.md)); so does the MCP
tool `tls_check` ([mcp.md](mcp.md)), and since v0.67 the app
([below](#in-the-app)).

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
  bundle. Phones do not let an app read it; there `system` is `null`. The
  store is the crate's `system-trust` feature (on by default, for the CLI);
  the app builds without it.

| Public web | This system | Verdict |
|---|---|---|
| valid | — | **ok**, or **expires soon** within 14 days |
| unknown issuer | valid | **system only**: a CA installed on this device. Normal for a company's internal hosts; for a public site it is interception |
| unknown issuer, issuer named after an interceptor | any | **intercepted** by that product |
| unknown issuer | unknown issuer, or not readable | **untrusted**: self-signed, a private CA not installed here, a captive portal |
| expired / not valid yet / another name / other | — | **expired**, **not valid yet** (or the clock), **wrong name**, **invalid** |
| the handshake breaks off | | **handshake failed**: reset or closed (a filter or DPI), an alert, no TLS on that port (a plain-text answer is named as such) |
| valid (or system only), and the server staples an OCSP answer saying *revoked* | | **revoked** ([below](#transparency-and-ocsp)) |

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
  X25519MLKEM768 with a browser agrees X25519 with hoplens; which groups
  the server takes is asked separately in the app ([key exchange
  groups](#key-exchange-groups), since v0.81).
- **HTTP** (web ports — 443, 4443, 5001, 6443, 8443, 9443 — or an
  `https://` URL; `--no-http` skips it):
  `GET path` over HTTP/1.1: the status, the `Server` header and a redirect's
  `Location`.
- **Certificate**: the server's names (subject alternative names), validity,
  days left, key, the issuer chain as sent; `--chain` every certificate with
  its SHA-256 and its Certificate Transparency timestamps.
- **Transparency** and **OCSP**: what the certificate and the handshake carry
  about the certificate's publication and revocation
  ([below](#transparency-and-ocsp)).
- **Versions and ciphers** (on request, `hoplens_tls::accepts`): every
  protocol version and cipher suite the server accepts, not only the one
  agreed ([below](#versions-and-ciphers)).

Exit status: 0 when the verdict is ok, 1 for anything to look at (expiring,
system only, intercepted, invalid, revoked, handshake failed, STARTTLS
refused, stripped or failed), 2 when TCP does not connect. `--json` prints
`hoplens-tls/1`.

## Targets

`hoplens tls` takes a host (`example.com`, port 443), `host:port`,
`[IPv6]:port`, or a URL whose scheme gives the port and how to connect:

| Scheme | Port | |
|---|---|---|
| `https://` | 443 | TLS, then `GET` of the URL's path |
| `smtps://`, `imaps://`, `pop3s://`, `ldaps://`, `ftps://` | 465, 993, 995, 636, 990 | TLS from the first byte |
| `smtp://`, `imap://`, `pop3://`, `ldap://`, `ftp://` | 25, 143, 110, 389, 21 | STARTTLS |
| `postgres://`, `postgresql://`, `mysql://` | 5432, 3306 | STARTTLS |

A port in the URL replaces the scheme's (`smtp://mx.example.com:587`).
Credentials in it (`ldap://cn=admin:secret@dc1`, `postgres://app:pw@db/x`)
are dropped and never printed; the path and query of anything but `https://`
are ignored. With a URL, `--starttls` is refused: the scheme says it already.
`http://` is refused too — plain HTTP has no TLS.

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
| XMPP | 5222 (clients), 5269 (servers) | the stream to the server's name, its features, `<starttls/>` → `<proceed/>` |
| MySQL, MariaDB | 3306 | the server's handshake (its version is the greeting; no SSL capability means TLS is off), then the `SSLRequest` packet |

`--starttls smtp|imap|pop3|ldap|ftp|postgres|xmpp|mysql` asks for one on
another port (SMTP on 2526, IMAP on 1143); `--starttls none` checks TLS from
the first byte on a port of the table. A URL's scheme decides by itself
([targets](#targets)). XMPP's stream goes to the server's name (`--sni`
when the XMPP domain is another name than the host, as with SRV records),
and an unknown domain ends it with `host-unknown`.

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

## Transparency and OCSP

**Certificate Transparency**: a publicly trusted CA logs every certificate
it issues and embeds the logs' signed timestamps (SCTs) in it; browsers
want two or more. The **Transparency** line says how many there are and
whether their signatures check (below); `--chain` lists each SCT — its
log and operator, its date, whether it came in the handshake, what its
signature says. A company CA or an interceptor usually embeds none —
another sign of the interception the trust stores already show — and
`hoplens tls` then says "no SCTs (browsers ask them only of certificates
from public CAs)" for a certificate the public web does not trust. A server can also send SCTs in the handshake
instead of the CA embedding them: since v0.78 the app reads them with
`hoplens_tls::handshake_scts`, one more hello built by hand ([versions and
ciphers](#versions-and-ciphers)) — TLS 1.2 with the
signed_certificate_timestamp extension, whose ServerHello comes in plain
text. TLS 1.3 sends them encrypted, with the certificate, out of reach of
a hello read without a key; a server of TLS 1.3 only shows none.
`hoplens tls` (since v0.83) sends that hello when the certificate carries
no SCTs, and with `--chain`: one more connection.

**SCTs, checked** (since v0.80 the app, since v0.83 `hoplens tls`, for
every check): `hoplens_tls::transparency`
(`core/tls/src/transparency.rs`) checks each SCT's signature with the log's
key from **Chromium's log list**, the list Chrome itself goes by, carried
in the core (`core/tls/src/ct_logs.rs`, made by
`core/tls/tool/ct_log_list.py` from Chromium's
`components/certificate_transparency/data/log_list.json`, BSD-3-Clause:
`core/tls/LICENSE.chromium`, and in the app's Open-source licenses ›
Data). An embedded SCT signs RFC 6962's precertificate — the
certificate's TBS without the SCT list, after the SHA-256 of the issuer's
key, so the issuer must have been sent; a handshake's signs the
certificate itself. Each SCT is **valid**, **invalid** (a log of the list,
a signature that does not check: no promise to publish at all),
**unknown log** (a test log, or one gone from the list), or not checked
(the issuer missing, an algorithm ring has not). Then, as Chrome counts
it: valid SCTs from at least two operators, two of them — three embedded
in a certificate valid over 180 days. A hint only: Chrome also weighs each
log's state when the SCT was made. Offline: the logs are not asked
anything. The test vectors are certificate-transparency-go's
(`core/tls/testdata`). The list is refreshed with each dependency update
([dependencies.md](dependencies.md)); a log added since shows as unknown.

**OCSP stapling**: the server can attach its CA's signed answer about its
certificate to the handshake (rustls asks for it). The **OCSP** line shows
its status (good, revoked, unknown) and its dates; a stapled *revoked* turns
the verdict to **revoked** (a failure in the doctor). Since v0.80 the app
checks its signature (`hoplens_tls::stapled_signed`, with the certificates
and the stapled answer `check_addr_chain` returns): by the issuer or a
responder it certified, and about this certificate — "signed by its CA",
or "its signature does not check". `hoplens tls` too since v0.83 (`signed`
in the JSON's `ocsp`); the doctor does not: a server gains little by
stapling a forged "good" over stapling none. Not
stapled is normal and not shown: many CAs, Let's Encrypt among them, no
longer run OCSP and publish revocations in CRLs only.

## Revocation from the CA

Since v0.78, `hoplens_tls::revocation` (`core/tls/src/revocation.rs`) asks
the certificate's CA itself, at the addresses the certificate names, and
the app does it after each check (`check_addr_chain` hands it the
certificates as sent):

1. **OCSP**: the responder in Authority Information Access gets an
   RFC 6960 request (the issuer's name and key hashed with SHA-1, the
   serial) by `POST` over plain HTTP. The issuer is the next certificate
   the server sent, or the one AIA's caIssuers points at.
2. **CRL**, if OCSP is not named or does not answer: the CRL Distribution
   Point is downloaded (12 MB at most) and searched for the serial.
   Since v0.80 a **partitioned** CRL (an Issuing Distribution Point, as
   Let's Encrypt's shards have) must be the partition the certificate
   names — another, a list of CA certificates only, of some reasons only,
   or an indirect one is no answer — and a **delta CRL** (FreshestCRL in
   the list or the certificate, RFC 5280 5.2.4) is read after the full
   list: a revocation since then counts, and a certificate on hold that
   the delta takes off (removeFromCRL) is good again. A delta that cannot
   be read leaves the full list's answer, with why.

The answer comes over plain HTTP, where anyone in between could forge it,
so its **signature is checked** — by the issuer's key, or an OCSP
responder certificate the issuer signed for OCSP signing (x509-parser's
`verify` with ring). A signature that does not check is no answer (the next
source is asked); one ring cannot check (an unusual algorithm) is kept and
said so. A signed *revoked* makes the app's verdict **revoked**; no answer
leaves the verdict as it was, with why (no addresses, self-signed, the
responder down, the list too big). Times: 5 s for each connection and read,
redirects followed twice.

The CA learns which certificate was asked about and from which address,
as with the phone's own check ([privacy.md](privacy.md)).

`hoplens tls --revocation` (since v0.83) asks the same after the
handshake, while anything else asked runs: a **Revocation** line, what
was tried when nothing answered, and `revocation` in `--json` as the app
writes it (`source`, `url`, `status`, `revoked`, `this_update`,
`next_update`, `signed`, `reason`, `tried`, `delta`, `text`). A signed
*revoked* makes the verdict "the certificate is revoked" and the exit
status 1. A lab run, a private CA whose CRL revokes the server's
certificate ([the lab](#versions-and-ciphers)):

```text
$ hoplens tls 127.0.0.1:8444 --sni lab.test --revocation
TLS to 127.0.0.1:8444 (127.0.0.1)
  SNI          lab.test
  Times        TCP 0 ms · TLS 4 ms
  Connection   TLS 1.3 · TLS13_AES_256_GCM_SHA384 · secp384r1
  Certificate  lab.test
               valid 2026-12-23 → 2027-01-22, 29 days left · RSA 2048-bit
               issued by HopLens Lab CA
  Trust        public web (Mozilla roots): no, unknown issuer · this system: no, unknown issuer
  Transparency no SCTs (browsers ask them only of certificates from public CAs)
  Revocation   revoked on 2026-12-23, says its CA's revocation list (CRL)
Verdict (attention): the certificate is revoked on 2026-12-23, says its CA's revocation list (CRL).
```

## Versions and ciphers

Since v0.77, `hoplens_tls::accepts` (`core/tls/src/accepts.rs`) asks a
server which versions, SSL 3.0 to TLS 1.3, and which cipher suites it
accepts. rustls speaks only TLS 1.2 and 1.3 with a few strong suites, so
the ClientHellos are built by hand and only the ServerHello (or an alert)
is read: the connection is dropped before a key is agreed, nothing is
decrypted, and plain TCP is enough — no raw sockets, as on a phone.

- For each version, one hello offers every suite IANA lists that a server
  can choose without a secret set up beforehand (rustls' copy of the
  registry, without PSK, SRP, Kerberos and GOST): 5 for TLS 1.3, about 240
  for the older versions, strongest first, at most 128 a hello (some
  servers refuse longer lists). The server's choice is noted and the hello
  sent again without it, until the server refuses; a `protocol_version`
  alert ends that version at once. The five versions are asked at the same
  time, each one connection after the other.
- A version is accepted when the ServerHello names it (TLS 1.3 in its
  supported_versions; a HelloRetryRequest counts, it names the suite too).
  A server answering an older hello with another version ("answers with TLS
  1.0") does not accept that one.
- **Order**: when two or more suites are accepted, one more hello offers
  them turned round. The same first choice means the server keeps an order
  of its own, and the list is in it; otherwise it takes the client's.
- The hellos carry SNI, the NIST curves, x25519, x448, brainpool and the
  binary curves old servers want for ECDHE (FFDHE groups only for TLS 1.3:
  RFC 7919 keeps a server with its own DH parameters from choosing DHE when
  they are offered), every signature scheme down to SHA-1, and a padding
  extension when a hello would be 256 to 511 bytes long (RFC 7685).
  STARTTLS ports get their exchange before each hello.

Each suite is graded by its name:

| Grade | Suites |
|---|---|
| **strong** | forward secrecy (ECDHE, DHE) and authenticated encryption (GCM, ChaCha20-Poly1305, CCM); TLS 1.3's |
| **legacy** | forward secrecy with CBC, or CCM_8's short tag |
| **no forward secrecy** | the RSA key exchange and static (EC)DH: a stolen server key decrypts recorded traffic |
| **weak** | no encryption, anonymous (no certificate), export grade, RC4, DES, 3DES and IDEA (64-bit blocks), RC2, MD5 |

The whole is **ok** with TLS 1.3, no older version than 1.2 and forward
secrecy only; **dated** with TLS 1.0 or 1.1 (deprecated, RFC 8996), a suite
without forward secrecy, or no TLS 1.3; **weak** with SSL 3.0 or a weak
suite. A typical server takes 30 to 60 connections (the groups below
included); a server that drops hellos it does not like without answering
costs the timeout (5 s) for that version.

### Key exchange groups

Since v0.81 the same check asks which TLS 1.3 key exchange groups the
server accepts, beside the versions (`Accepts::groups`): one hello for
each of 21 groups — the hybrid post-quantum X25519MLKEM768,
SecP256r1MLKEM768 and SecP384r1MLKEM1024, ML-KEM alone, x25519, the NIST
and brainpool curves, x448, curveSM2, FFDHE 2048 to 8192 and Kyber's 2024
draft — naming only that group in supported_groups and sending **no key
share**. A server that takes it answers with a HelloRetryRequest naming it
(RFC 8446 4.1.4), one that does not with an alert; no key is agreed and
nothing is computed, so ML-KEM needs no code in hoplens. A last hello
offers all of them: the group it names is the one the server **prefers**
(its own choice, or the client's first if it follows the client). A
`protocol_version` alert ends the groups at once: TLS 1.3 is not
accepted. **Post-quantum** means ML-KEM, alone or with a classic curve:
traffic recorded today stays private when a quantum computer can break
the curves ("harvest now, decrypt later"). The app shows them as
**Key exchange (TLS 1.3)**: "X25519MLKEM768 (post-quantum, preferred),
x25519 and secp256r1", Post-quantum or Classic beside it. TLS 1.2's
curves are not asked (their choice comes in the ServerKeyExchange, after
the certificate).

`hoplens tls --versions` (since v0.83) and the app (below) ask on request.
The CLI lists each version with what the server said and the suites it
took, in the server's order when it keeps one, with why a suite is not
strong, and TLS 1.3's key exchange groups ([below](#key-exchange-groups)); a **weak** grade (SSL 3.0, a weak suite) or none accepted makes
the exit status 1, **dated** is said but not a failure. The versions are
asked even when the handshake itself fails: a server of TLS 1.0 only
shows up there. A run against the same server, modern settings:

```text
$ hoplens tls 127.0.0.1:8444 --sni lab.test --versions
  …
  Versions     dated: accepts TLS 1.2 and TLS 1.3; 6 cipher suites without forward secrecy (54 connections)
                 TLS 1.3  yes, 3 suites
                   TLS13_AES_128_GCM_SHA256
                   TLS13_AES_256_GCM_SHA384
                   TLS13_CHACHA20_POLY1305_SHA256
                 TLS 1.2  yes, 20 suites
                   TLS_DHE_RSA_WITH_AES_128_GCM_SHA256
                   …
                   TLS_DHE_RSA_WITH_AES_128_CBC_SHA — CBC
                   …
                   TLS_RSA_WITH_AES_256_GCM_SHA384 — RSA key exchange: no forward secrecy
                 TLS 1.1  no: refused: protocol_version
                 TLS 1.0  no: refused: protocol_version
                 SSL 3.0  no: refused: handshake_failure
  Key exchange x25519 (preferred), secp256r1, secp384r1, secp521r1, x448, ffdhe2048, ffdhe3072, ffdhe4096, ffdhe6144 and ffdhe8192: none post-quantum
```

The lab: a CA made with `openssl ca` (its CRL Distribution Point
`http://127.0.0.1:8099/ca.crl`, the server's certificate revoked, the CRL
served by `python3 -m http.server`) and `openssl s_server -www` with its
defaults (OpenSSL 3.0), which offer the RSA key exchange in TLS 1.2.

Both add it to `hoplens-tls/1` as `accepts`:

```json
"accepts": {
  "versions": [
    {"version": "tls1.3", "accepted": true, "server_order": false, "note": null,
     "suites": [{"name": "TLS13_AES_128_GCM_SHA256", "id": "0x1301", "strength": "strong"}]},
    {"version": "tls1.1", "accepted": false, "server_order": null,
     "note": "refused: protocol_version", "suites": []}
  ],
  "groups": {
    "accepted": [{"name": "X25519MLKEM768", "id": "0x11ec", "post_quantum": true},
                 {"name": "x25519", "id": "0x001d", "post_quantum": false}],
    "preferred": "X25519MLKEM768", "note": null,
    "text": "X25519MLKEM768 (post-quantum, preferred) and x25519"
  },
  "grade": "ok", "text": "accepts TLS 1.2 and TLS 1.3, with 6 cipher suites, all with forward secrecy",
  "hellos": 38
}
```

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
  STARTTLS port (25, 587, 2525, 143, 110, 389, 3268, 21, 5222, 5269, 5432,
  3306) the upgrade comes first: refused or stripped is a warning, a broken
  exchange a failure. A stapled *revoked* is a failure.

## In the app

Since v0.67: **Tools › TLS check**, a target's **Ports** tab (its first
row) and a TLS port in a port scan's results open it. The field takes what
`hoplens tls` takes — `host`, `host:port`, `[v6]:port` or a URL
(`https://`, `smtp://`, `imaps://`, `ldaps://`, `postgres://`…) — read by
the same parser, `hoplens_tls::Target`, so the same rules pick the port,
STARTTLS and the HTTP request. The address comes from the app's resolver, with
the IP version chosen for the target (NAT64 on an IPv6-only network).

The screen shows the verdict as a card (a headline and the core's
sentence), then the certificate (names, validity and days left, the issuer
chain, the key), trust (the public web, revocation from its CA — since
v0.78, asked once the check is done, [above](#revocation-from-the-ca) —
the stapled OCSP answer and whether its CA signed it, the Certificate
Transparency logs embedded in the certificate and those of a TLS 1.2
handshake, by name with whether each signature checks and whether they
meet Chrome's policy — since v0.80), STARTTLS with
the server's greeting, the
connection, the HTTP answer, the time of each step and the chain as sent,
each certificate with its SHA-256 (a tap copies it). Shared as text, an
image or JSON; the JSON's `tls` object is `hoplens-tls/1`, as
`hoplens tls --json` writes it. Kept in the History, and Run again checks
it again.

**Versions and ciphers** (since v0.77): below the connection, **Check
which versions and ciphers it accepts** asks the server
([above](#versions-and-ciphers)) — some 30 to 60 connections, so only on a
tap. A card grades the whole (current, outdated, weak) with the core's
sentence, then each version from TLS 1.3 to SSL 3.0 says Yes (deprecated
or broken for the old ones) or No with the server's answer, and lists its
suites with why one is not strong ("3DES, 64-bit blocks", "CBC", "RSA key
exchange: no forward secrecy"). The answer joins the check's history entry
and what is shared.

**This phone's own trust** (since v0.72). A phone does not let an app read
its trust store, but it does let an app ask its certificate check: iOS's
`SecTrust` and Android's `X509TrustManager`, through
`rustls-platform-verifier` (`app/rust/src/device_trust.rs`). The app passes
it to the core as `Trust::with_device`, in place of the desktop's system
store, so **Trust** shows two answers — the public web (Mozilla's roots, as
browsers use) and this phone — and a certificate from a CA that a
configuration profile, a device manager or the user installed reads as
**trusted by this phone only** (`system_only`) instead of "not trusted".
Interceptors are still named by their issuer (antivirus, TLS-inspecting
proxies, Qaznet). The same trust is used by the port scan's TLS answers and
the Network doctor, whose interception check then needs no "cannot be read
here".

The platform's check is the one the phone's apps get, so it does what they
do: it may ask the certificate authority online whether the end-entity
certificate was revoked (OCSP, or a CRL, at the addresses in the
certificate; Android's check does this softly, a failure to reach them is
not a failure) and, on iOS, download a missing intermediate certificate.
Those requests leave from the phone, to the CA, and say which certificate
was checked ([privacy.md](privacy.md)). On Android the check is its Kotlin
part (`org.rustls:rustls-platform-verifier`, from the rustls project's
Maven archive on GitHub, the version read from `app/rust/Cargo.lock`),
which `MainActivity` hands the JVM through `PlatformTrust.init` before Dart
opens the library; until that has worked, the app checks against Mozilla's
roots only. That component brings its own network security config, which
lets Android's HTTP stack fetch CRLs over plain HTTP from the CAs' servers;
the app's own checks run in Rust on plain sockets and are not affected by
it. iOS links `Security.framework` for it (the bridge's podspec).

**Port scan.** Once a scan is done, its open web and TLS ports are asked
what they are (`hoplens_scan::web_answers`, four at a time, 3 s each):
`GET /` on HTTP ports (80, 81, 631, 3000, 3128, 5000, 8000, 8008, 8080,
8081, 8088, 8888, 9000, 9090, 10000) for the status, `Server` and a
redirect's `Location`; the TLS check on TLS ports (443, 465, 563, 636, 853,
990, 993, 995, 3269, 5061 and the HTTPS ports 4443, 5001, 6443, 8443, 9443,
with `GET /` on the latter). A port's row shows "HTTP 302 to /login ·
lighttpd/1.4.76" and "Not trusted · OpenWrt · self-signed · 3370 days
left". The name the user typed is sent as SNI and `Host`, else the
address; an HTTPS port that answers in plain text gets `GET /` instead.
STARTTLS ports are left alone: that takes a plain-text exchange. A tap on
a TLS port opens its TLS check.

## Not checked

In the doctor, revocation beyond a stapled answer and the signatures of
SCTs and stapled OCSP answers (the app and `hoplens tls` check them); SCTs
in a TLS 1.3 handshake; HSTS, SSL 2.0 (its hello has another format),
TLS 1.2's curves, and client certificates — the backlog in
[ROADMAP.md](../ROADMAP.md).
