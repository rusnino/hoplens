//! Small helpers for the text output.

use std::time::Duration;

pub fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// A latency for a table cell: "12.3", or "-" when there is none.
pub fn cell(v: Option<f64>) -> String {
    v.map_or_else(|| "-".into(), |v| format!("{v:.1}"))
}

/// `name (ip)` when a name is known, else the address.
pub fn named(ip: impl std::fmt::Display, name: Option<&str>) -> String {
    match name {
        Some(n) if !n.is_empty() => format!("{n} ({ip})"),
        _ => ip.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells() {
        assert_eq!(cell(Some(1.24)), "1.2");
        assert_eq!(cell(Some(12.0)), "12.0");
        assert_eq!(cell(None), "-");
        assert_eq!(ms(Duration::from_micros(1500)), 1.5);
        assert_eq!(
            named("192.0.2.1", Some("r1.example")),
            "r1.example (192.0.2.1)"
        );
        assert_eq!(named("192.0.2.1", Some("")), "192.0.2.1");
        assert_eq!(named("192.0.2.1", None), "192.0.2.1");
    }
}
