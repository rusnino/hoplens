//! A domain controller's clock: the `currentTime` attribute of its root DSE,
//! which Active Directory lets anyone read over LDAP without logging in.
//! Kerberos refuses tickets when this device's clock is more than five
//! minutes off the domain controller's, so that is the clock that matters
//! for a company network.

use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

use crate::http::days_from_civil;

/// A search of the root DSE (base "", scope base, filter
/// `(objectClass=*)`) for `currentTime`: message 2, no bind before it
/// (anonymous).
const ROOT_DSE_TIME: &[u8] = b"\x30\x32\x02\x01\x02\x63\x2d\x04\x00\x0a\x01\x00\x0a\x01\x00\x02\x01\x00\x02\x01\x00\x01\x01\x00\x87\x0bobjectClass\x30\x0d\x04\x0bcurrentTime";

/// The server's `currentTime` as a Unix time.
pub fn current_time(addr: SocketAddr, timeout: Duration) -> io::Result<i64> {
    let mut sock = TcpStream::connect_timeout(&addr, timeout)?;
    sock.set_read_timeout(Some(timeout))?;
    sock.set_write_timeout(Some(timeout))?;
    sock.write_all(ROOT_DSE_TIME)?;
    // An entry, then "search done"; a few messages at most.
    for _ in 0..4 {
        let (tag, body) = element(&mut sock)?;
        if tag != 0x30 {
            break;
        }
        match answer(&body) {
            Answer::Time(t) => return Ok(t),
            Answer::Done => break,
            Answer::Other => {}
        }
    }
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        "no currentTime in the root DSE (not Active Directory)",
    ))
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Time(i64),
    Done,
    Other,
}

/// One LDAP message's contents: an entry with `currentTime`, the end of the
/// search, or something else.
fn answer(message: &[u8]) -> Answer {
    let mut m = message;
    let Some((0x02, _id)) = tlv(&mut m) else {
        return Answer::Other;
    };
    match tlv(&mut m) {
        // SearchResultEntry: objectName, attributes.
        Some((0x64, mut entry)) => {
            let _name = tlv(&mut entry);
            let Some((0x30, mut attributes)) = tlv(&mut entry) else {
                return Answer::Other;
            };
            while let Some((0x30, mut attribute)) = tlv(&mut attributes) {
                let Some((0x04, kind)) = tlv(&mut attribute) else {
                    continue;
                };
                let Some((0x31, mut values)) = tlv(&mut attribute) else {
                    continue;
                };
                if kind.eq_ignore_ascii_case(b"currentTime") {
                    if let Some(t) = tlv(&mut values)
                        .and_then(|(_, v)| generalized_time(&String::from_utf8_lossy(v)))
                    {
                        return Answer::Time(t);
                    }
                }
            }
            Answer::Other
        }
        // SearchResultDone.
        Some((0x65, _)) => Answer::Done,
        _ => Answer::Other,
    }
}

/// `20261217093015.0Z` (GeneralizedTime, UTC) as a Unix time.
fn generalized_time(s: &str) -> Option<i64> {
    let digits = s.get(..14)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) || !s.ends_with('Z') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| digits[r].parse::<i64>().ok();
    let (y, mo, d) = (n(0..4)?, n(4..6)?, n(6..8)?);
    let (h, mi, sec) = (n(8..10)?, n(10..12)?, n(12..14)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec)
}

/// One BER element from the socket.
fn element(r: &mut impl Read) -> io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 2];
    r.read_exact(&mut head)?;
    let len = match head[1] {
        n if n < 0x80 => usize::from(n),
        n @ 0x81..=0x83 => {
            let mut bytes = vec![0u8; usize::from(n & 0x7f)];
            r.read_exact(&mut bytes)?;
            bytes.iter().fold(0usize, |a, &b| a << 8 | usize::from(b))
        }
        _ => return Err(io::Error::new(io::ErrorKind::InvalidData, "not LDAP")),
    };
    if len > 256 * 1024 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not LDAP"));
    }
    let mut body = vec![0u8; len];
    r.read_exact(&mut body)?;
    Ok((head[0], body))
}

/// One BER element from the front of `data`.
fn tlv<'a>(data: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
    let (&tag, rest) = data.split_first()?;
    let (&first, mut rest) = rest.split_first()?;
    let len = if first < 0x80 {
        usize::from(first)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 3 || rest.len() < n {
            return None;
        }
        let (bytes, after) = rest.split_at(n);
        rest = after;
        bytes.iter().fold(0usize, |a, &b| a << 8 | usize::from(b))
    };
    if rest.len() < len {
        return None;
    }
    let (value, after) = rest.split_at(len);
    *data = after;
    Some((tag, value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::thread;

    /// What Active Directory answers: the entry with currentTime, then done.
    const AD_ANSWER: &[u8] = b"\x30\x2d\x02\x01\x02\x64\x28\x04\x00\x30\x24\x30\x22\x04\x0bcurrentTime\x31\x13\x04\x1120261217093015.0Z\x30\x0c\x02\x01\x02\x65\x07\x0a\x01\x00\x04\x00\x04\x00";

    #[test]
    fn the_request_is_well_formed() {
        let mut d = ROOT_DSE_TIME;
        let (tag, mut message) = tlv(&mut d).unwrap();
        assert!(d.is_empty() && tag == 0x30);
        assert_eq!(tlv(&mut message), Some((0x02, &[2u8][..])));
        let (tag, mut search) = tlv(&mut message).unwrap();
        assert!(message.is_empty() && tag == 0x63);
        let parts: Vec<(u8, &[u8])> = std::iter::from_fn(|| tlv(&mut search)).collect();
        assert!(search.is_empty());
        assert_eq!(
            parts,
            [
                (0x04, &b""[..]),
                (0x0a, &[0][..]),
                (0x0a, &[0][..]),
                (0x02, &[0][..]),
                (0x02, &[0][..]),
                (0x01, &[0][..]),
                (0x87, &b"objectClass"[..]),
                (0x30, &b"\x04\x0bcurrentTime"[..]),
            ]
        );
    }

    /// 2026-12-17 09:30:15 UTC.
    fn when() -> i64 {
        days_from_civil(2026, 12, 17) * 86_400 + 9 * 3600 + 30 * 60 + 15
    }

    #[test]
    fn times() {
        assert_eq!(generalized_time("19700101000000.0Z"), Some(0));
        assert_eq!(generalized_time("20261217093015.0Z"), Some(when()));
        assert_eq!(generalized_time("20261217093015Z"), Some(when()));
        assert_eq!(generalized_time("2026121709301"), None);
        assert_eq!(generalized_time("20261317093015.0Z"), None);
        assert_eq!(generalized_time("20261217093015.0+0500"), None);
    }

    #[test]
    fn a_domain_controllers_time() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut sock, _) = listener.accept().unwrap();
            let mut request = vec![0u8; ROOT_DSE_TIME.len()];
            sock.read_exact(&mut request).unwrap();
            assert_eq!(request, ROOT_DSE_TIME);
            sock.write_all(AD_ANSWER).unwrap();
        });
        assert_eq!(current_time(addr, Duration::from_secs(2)).unwrap(), when());
    }

    #[test]
    fn the_answers_messages() {
        let mut r = AD_ANSWER;
        let (_, entry) = element(&mut r).unwrap();
        assert_eq!(answer(&entry), Answer::Time(when()));
        let (_, done) = element(&mut r).unwrap();
        assert_eq!(answer(&done), Answer::Done);
        assert!(r.is_empty());
    }
}
