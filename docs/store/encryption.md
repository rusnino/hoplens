# Encryption inventory

What cryptography HopLens ships, for App Store export compliance and the
French encryption declaration (ANSSI). Keep it in step with the code: when
this page changes, the App Store Connect answers and the ANSSI declaration
may need to change too. Not legal advice.

## Where HopLens uses cryptography

Only in bandwidth tests against the user's own [xfr](https://github.com/lance0/xfr)
server (xfr 0.15.1, client side, `core/bandwidth`). Ping, traceroute, monitor,
DNS, ASN, WHOIS and network info use none, and so do bandwidth tests against
iperf3 servers (since v0.9, `core/bandwidth/src/iperf3.rs`): the iperf3
protocol is plaintext, and HopLens does not implement iperf3's optional RSA
authentication. Links open in the system browser,
which uses the operating system's encryption. Nothing contacts a server run by
the developer.

| Test mode | Test data | Control messages | Authentication |
|---|---|---|---|
| TCP or UDP, no key | Plain | Plain | None |
| TCP or UDP, pre-shared key | Plain | ChaCha20-Poly1305 when the server supports `protected_control_v1` | Mutual HMAC-SHA256 challenge–response |
| QUIC, no key | TLS 1.3 | TLS 1.3 | None: the server's self-signed certificate is not verified |
| QUIC, pre-shared key | TLS 1.3 | TLS 1.3, plus ChaCha20-Poly1305 when supported | HMAC-SHA256 bound to the TLS session (RFC 9266 exporter) |

## Algorithms

| Algorithm | Parameters | Key size | Purpose | Crate |
|---|---|---|---|---|
| AES | GCM (AEAD); QUIC header protection | 128 and 256 bits | QUIC packets (TLS 1.3 suites) | rustls 0.23, ring 0.17 |
| ChaCha20-Poly1305 | AEAD; QUIC header protection | 256 bits | QUIC packets; xfr protected control channel | ring 0.17; chacha20poly1305 0.11 |
| ECDHE | X25519, P-256, P-384 | 256 and 384 bits | TLS 1.3 key exchange | rustls 0.23, ring 0.17 |
| HKDF | SHA-256, SHA-384 | 128- and 256-bit outputs | TLS 1.3 key schedule; control-channel keys from the PSK and both nonces | ring 0.17; hkdf 0.13, sha2 0.11 |
| HMAC | SHA-256, 256-bit random nonces | The PSK (up to 1024 bytes) | Client–server authentication | hmac 0.13 |
| TLS exporter | RFC 9266, `EXPORTER-Channel-Binding` | 256 bits | Binds PSK authentication to the QUIC session | rustls 0.23 |

HopLens neither signs data nor verifies signatures. Session keys are
ephemeral; the optional PSK is typed by the user and not stored.

Linked but not called: xfr's HTTPS client (reqwest with rustls, for its
Prometheus push gateway) and certificate generator (rcgen, for its server
mode).

To list the crypto crates in the iOS build:

```bash
cd app/rust && cargo tree --target aarch64-apple-ios -e normal --prefix none \
  | sort -u | grep -E '^(ring|aws-lc-rs|rustls|quinn|chacha20poly1305|hkdf|hmac|sha2|rcgen|reqwest) '
```

A new crate, algorithm or protocol in that list (for example an xfr update
that brings aws-lc-rs or post-quantum key exchange) means updating this page
and asking ANSSI whether the declaration needs an update.

## App Store Connect

`ITSAppUsesNonExemptEncryption = YES`. Proprietary algorithms — No; standard
algorithms instead of, or in addition to, Apple's — Yes. Distribution in
France — upload the ANSSI attestation, or leave France out until it arrives.

## France (ANSSI)

Status: prepared, not filed yet. The developer's personal details stay out of
this repository.

- Filed online at
  [demarche.numerique.gouv.fr](https://demarche.numerique.gouv.fr/commencer/declaration-relative-a-un-moyen-de-cryptologie)
  ("Déclaration relative à un moyen de cryptologie"), by the developer as a
  natural person; operations: supply in France and import from outside the
  EU; no "grand public" classification requested. One declaration covers the
  iOS and the Android app.
- File at least one month before France goes live: within that month ANSSI
  may ask for more information
  ([décret 2007-663](https://www.legifrance.gouv.fr/loda/id/JORFTEXT000000646995),
  art. 4–5).
- The technical attachment is the tables above, in French.
- After the attestation: App Store Connect → App Information → App
  Encryption Documentation → upload it. Apple then gives a code; add it to
  `app/ios/Runner/Info.plist` as `ITSEncryptionExportComplianceCode`.

## Keeping it accurate

CI fails when the cryptography crates shipped in the app change
(`.github/scripts/check-crypto-crates.py`, in the core workflow's licences
job): it lists the crypto-related crates in `app/rust/Cargo.lock` by name
and version line and compares them with
[crypto-crates.txt](crypto-crates.txt). Before updating that list
(`python3 .github/scripts/check-crypto-crates.py --update`), review the
tables above — and, if the algorithms or their use changed, the App Store
export answers and the ANSSI declaration.
