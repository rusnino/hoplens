# Test data

`ct-*.der` are the RFC 6962 test vectors of Google's certificate-transparency-go
(`testdata/certs.go` and `testdata/keys.go`, converted to DER):

- `ct-ca-cert.der` — `CACertPEM`, the issuer;
- `ct-embedded-cert.der` — `TestEmbeddedCertPEM`, a certificate with a valid
  embedded SCT;
- `ct-invalid-embedded-cert.der` — `TestInvalidEmbeddedCertPEM`, one whose SCT
  does not verify;
- `ct-log-key.der` — `LogPublicKeyPEM`, the test log's key.

Copyright 2016 Google LLC. All Rights Reserved. Licensed under the Apache
License, Version 2.0 (http://www.apache.org/licenses/LICENSE-2.0); source:
https://github.com/google/certificate-transparency-go/tree/master/testdata.
Used only by `cargo test`.
