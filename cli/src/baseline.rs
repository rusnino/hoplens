//! `hoplens doctor --save` and `--compare`: what changed since a run saved
//! while the network worked (the comparison itself is in
//! `hoplens_doctor::baseline`, shared with the app). A baseline is the
//! doctor's own `hoplens-doctor/1` JSON, so a `hoplens doctor --json` saved
//! by hand works too. See docs/doctor.md.

use std::path::Path;

use anyhow::Context as _;
pub use hoplens_doctor::baseline::{changes, Baseline, Change};
use serde_json::Value;

/// A baseline is a few kilobytes; more is not one.
const MAX_BASELINE: u64 = 1024 * 1024;

/// A baseline compared with this run.
pub struct Comparison {
    pub file: String,
    pub time: String,
    pub changes: Vec<Change>,
}

pub fn load(path: &Path) -> anyhow::Result<Baseline> {
    use std::io::Read;
    let mut text = String::new();
    std::fs::File::open(path)
        .with_context(|| format!("cannot open {}", path.display()))?
        .take(MAX_BASELINE)
        .read_to_string(&mut text)
        .with_context(|| format!("cannot read {}", path.display()))?;
    let v: Value =
        serde_json::from_str(&text).with_context(|| format!("{} is not JSON", path.display()))?;
    Baseline::from_json(&v).map_err(|e| anyhow::anyhow!("{}: {e}", path.display()))
}

/// The text section, before the doctor's verdict.
pub fn text(c: &Comparison) -> String {
    if c.changes.is_empty() {
        return format!(
            "Since {} ({}): nothing changed in the configuration or the results.\n",
            c.time, c.file
        );
    }
    let width = c
        .changes
        .iter()
        .map(|x| x.what.chars().count())
        .max()
        .unwrap_or(8);
    let mut out = format!("Since {} ({}):\n", c.time, c.file);
    for x in &c.changes {
        out += &format!("  {:<width$}  {} → {}\n", x.what, x.before, x.after);
    }
    out
}

/// The Markdown section, after the report's layers.
pub fn markdown(c: &Comparison) -> String {
    let cell = |s: &str| s.replace('|', "\\|").replace('\n', " ");
    if c.changes.is_empty() {
        return format!(
            "\n**Since {}:** nothing changed in the configuration or the results.\n",
            cell(&c.time)
        );
    }
    let mut out = format!(
        "\n**Since {}** (a run saved then)\n\n| | Then | Now |\n|---|---|---|\n",
        cell(&c.time)
    );
    for x in &c.changes {
        out += &format!(
            "| {} | {} | {} |\n",
            cell(&x.what),
            cell(&x.before),
            cell(&x.after)
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(gateway: &str, web: &str) -> Value {
        json!({
            "format": "hoplens-doctor/1",
            "time": "2026-12-10 14:03 +05",
            "steps": [
                { "layer": "gateway", "status": "ok", "summary": format!("{gateway} answers in 2 ms") },
                { "layer": "web", "status": web, "summary": format!("web is {web}") }
            ],
            "facts": {
                "interfaces": [{ "name": "en0", "addresses": ["192.168.1.23/24"] }],
                "gateway": gateway
            }
        })
    }

    #[test]
    fn the_text_and_the_table() {
        let a = Baseline::from_json(&report("192.168.1.1", "ok")).unwrap();
        let b = Baseline::from_json(&report("10.0.0.1", "fail")).unwrap();
        let c = Comparison {
            file: "baseline.json".into(),
            time: a.time.clone(),
            changes: changes(&a, &b),
        };
        let out = text(&c);
        assert!(out.starts_with("Since 2026-12-10 14:03 +05 (baseline.json):\n  Gateway "));
        assert!(out.contains("  Gateway  192.168.1.1 → 10.0.0.1\n"), "{out}");
        let md = markdown(&c);
        assert!(md.contains("| Gateway | 192.168.1.1 | 10.0.0.1 |"), "{md}");
        let same = Comparison {
            changes: vec![],
            ..c
        };
        assert!(text(&same).contains("nothing changed"));
    }
}
