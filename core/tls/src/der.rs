//! Just enough DER for what the TLS check reads by hand: LDAP's StartTLS
//! answer and a stapled OCSP response. Nothing here checks a signature.

/// One element from the front of `data`: its tag and contents.
pub(crate) fn tlv<'a>(data: &mut &'a [u8]) -> Option<(u8, &'a [u8])> {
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

/// The next element when it has `tag`; otherwise `data` is left as it was.
pub(crate) fn take<'a>(data: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let mut d = *data;
    match tlv(&mut d) {
        Some((t, v)) if t == tag => {
            *data = d;
            Some(v)
        }
        _ => None,
    }
}

/// `YYYYMMDDHHMMSS[.f]Z` (GeneralizedTime in UTC) as a Unix time.
pub(crate) fn generalized_time(v: &[u8]) -> Option<i64> {
    let s = std::str::from_utf8(v).ok()?;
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

/// Howard Hinnant's days_from_civil: days since 1970-01-01.
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Standard base64 with padding, as CT log IDs are written.
/// A DER element: `tag`, its length, `content`.
pub(crate) fn encode(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    match content.len() {
        n if n < 0x80 => out.push(n as u8),
        n if n < 0x100 => out.extend([0x81, n as u8]),
        n if n < 0x10000 => out.extend([0x82, (n >> 8) as u8, n as u8]),
        n => out.extend([0x83, (n >> 16) as u8, (n >> 8) as u8, n as u8]),
    }
    out.extend_from_slice(content);
    out
}

/// The next element with `tag`, its tag and length included.
pub(crate) fn whole<'a>(data: &mut &'a [u8], tag: u8) -> Option<&'a [u8]> {
    let before = *data;
    take(data, tag)?;
    Some(&before[..before.len() - data.len()])
}

pub(crate) fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(A[(n >> (18 - 6 * i) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_and_base64() {
        assert_eq!(generalized_time(b"19700101000000Z"), Some(0));
        assert_eq!(
            generalized_time(b"20261217093015.0Z"),
            Some(days_from_civil(2026, 12, 17) * 86_400 + 34_215)
        );
        assert_eq!(
            crate::date(generalized_time(b"20000229120000Z").unwrap()),
            "2000-02-29"
        );
        assert_eq!(generalized_time(b"20261317093015Z"), None);
        assert_eq!(generalized_time(b"261217093015Z"), None);
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
    }

    #[test]
    fn elements() {
        let mut d: &[u8] = b"\x02\x01\x05\x04\x82\x00\x03abc\x30";
        assert_eq!(take(&mut d, 0x04), None, "another tag leaves it");
        assert_eq!(take(&mut d, 0x02), Some(&[5u8][..]));
        assert_eq!(tlv(&mut d), Some((0x04, &b"abc"[..])));
        assert_eq!(tlv(&mut d), None, "a truncated element");
    }
}
