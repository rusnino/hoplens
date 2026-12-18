//! A stapled OCSP response: what the certificate's CA said about it, as the
//! server attached it to the handshake (rustls asks for one). Read for a
//! person — the status and its dates. Its signature is not checked: a
//! server that staples a forged "good" gains nothing over stapling none,
//! and one that staples "revoked" says so about itself.

use crate::der::{generalized_time, take, tlv};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ocsp {
    pub status: OcspStatus,
    /// When the responder signed it.
    pub produced: Option<i64>,
    /// The status as of this time …
    pub this_update: Option<i64>,
    /// … until this one (when to expect a newer answer).
    pub next_update: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OcspStatus {
    Good,
    /// Revoked, at this Unix time.
    Revoked(Option<i64>),
    /// The responder does not know the certificate.
    Unknown,
    /// Not a successful OCSP response, or not one that could be read.
    Unreadable,
}

impl OcspStatus {
    pub fn id(&self) -> &'static str {
        match self {
            OcspStatus::Good => "good",
            OcspStatus::Revoked(_) => "revoked",
            OcspStatus::Unknown => "unknown",
            OcspStatus::Unreadable => "unreadable",
        }
    }
}

/// The first single response of a stapled OCSPResponse (RFC 6960).
pub(crate) fn parse(der: &[u8]) -> Ocsp {
    read(der).unwrap_or(Ocsp {
        status: OcspStatus::Unreadable,
        produced: None,
        this_update: None,
        next_update: None,
    })
}

fn read(der: &[u8]) -> Option<Ocsp> {
    let mut d = der;
    let mut response = take(&mut d, 0x30)?;
    // responseStatus: 0 is successful; the others carry no answer.
    if take(&mut response, 0x0a)? != [0] {
        return None;
    }
    let mut bytes = take(&mut take(&mut response, 0xa0)?, 0x30)?;
    let kind = take(&mut bytes, 0x06)?;
    // id-pkix-ocsp-basic, 1.3.6.1.5.5.7.48.1.1.
    if kind != b"\x2b\x06\x01\x05\x05\x07\x30\x01\x01" {
        return None;
    }
    let mut basic = take(&mut take(&mut bytes, 0x04)?, 0x30)?;
    let mut data = take(&mut basic, 0x30)?;
    let _version = take(&mut data, 0xa0);
    // responderID: byName [1] or byKey [2].
    let (id, _) = tlv(&mut data)?;
    if id != 0xa1 && id != 0xa2 {
        return None;
    }
    let produced = take(&mut data, 0x18).and_then(generalized_time);
    let mut responses = take(&mut data, 0x30)?;
    let mut single = take(&mut responses, 0x30)?;
    let _cert_id = take(&mut single, 0x30)?;
    let status = match tlv(&mut single)? {
        (0x80, _) => OcspStatus::Good,
        (0xa1, mut revoked) => {
            OcspStatus::Revoked(take(&mut revoked, 0x18).and_then(generalized_time))
        }
        (0x82, _) => OcspStatus::Unknown,
        _ => return None,
    };
    let this_update = take(&mut single, 0x18).and_then(generalized_time);
    let next_update = take(&mut single, 0xa0)
        .and_then(|mut n| take(&mut n, 0x18))
        .and_then(generalized_time);
    Some(Ocsp {
        status,
        produced,
        this_update,
        next_update,
    })
}

/// Test helpers: a DER element, and an OCSP response with `status` (the
/// certStatus element) built by hand.
#[cfg(test)]
pub(crate) mod build {
    pub fn el(tag: u8, content: &[u8]) -> Vec<u8> {
        let mut out = vec![tag];
        match content.len() {
            n if n < 0x80 => out.push(n as u8),
            n if n < 0x100 => out.extend([0x81, n as u8]),
            n => out.extend([0x82, (n >> 8) as u8, n as u8]),
        }
        out.extend_from_slice(content);
        out
    }

    pub fn response(status: &[u8]) -> Vec<u8> {
        let time = |s: &str| el(0x18, s.as_bytes());
        let cert_id = el(
            0x30,
            &[
                el(0x30, &[]),
                el(0x04, &[1; 20]),
                el(0x04, &[2; 20]),
                el(0x02, &[7]),
            ]
            .concat(),
        );
        let single = el(
            0x30,
            &[
                cert_id,
                status.to_vec(),
                time("20261217000000Z"),
                el(0xa0, &time("20261224000000Z")),
            ]
            .concat(),
        );
        let data = el(
            0x30,
            &[
                el(0xa2, &el(0x04, &[3; 20])),
                time("20261217010203Z"),
                el(0x30, &single),
            ]
            .concat(),
        );
        let basic = el(0x30, &[data, el(0x30, &[]), el(0x03, &[0])].concat());
        let bytes = el(
            0x30,
            &[
                el(0x06, b"\x2b\x06\x01\x05\x05\x07\x30\x01\x01"),
                el(0x04, &basic),
            ]
            .concat(),
        );
        el(0x30, &[el(0x0a, &[0]), el(0xa0, &bytes)].concat())
    }
}

#[cfg(test)]
mod tests {
    use super::build::{el, response};
    use super::*;

    #[test]
    fn statuses() {
        let good = parse(&response(&el(0x80, &[])));
        assert_eq!(good.status, OcspStatus::Good);
        assert_eq!(crate::date(good.produced.unwrap()), "2026-12-17");
        assert_eq!(crate::date(good.this_update.unwrap()), "2026-12-17");
        assert_eq!(crate::date(good.next_update.unwrap()), "2026-12-24");
        let revoked = parse(&response(&el(0xa1, &el(0x18, b"20261201120000Z"))));
        assert_eq!(
            revoked.status,
            OcspStatus::Revoked(crate::der::generalized_time(b"20261201120000Z"))
        );
        assert_eq!(parse(&response(&el(0x82, &[]))).status, OcspStatus::Unknown);
    }

    #[test]
    fn unreadable_answers() {
        // tryLater (3): no response bytes.
        assert_eq!(
            parse(&el(0x30, &el(0x0a, &[3]))).status,
            OcspStatus::Unreadable
        );
        assert_eq!(parse(b"junk").status, OcspStatus::Unreadable);
        let mut cut = response(&el(0x80, &[]));
        cut.truncate(cut.len() - 5);
        assert_eq!(parse(&cut).status, OcspStatus::Unreadable);
    }
}
