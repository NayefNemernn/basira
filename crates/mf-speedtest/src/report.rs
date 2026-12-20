//! Collects measurements and writes them as a readable report.

use std::fmt::Write;

#[derive(Clone, Debug)]
pub struct Measure {
    pub name: String,
    pub value: f64,
    pub unit: String,
    /// The most it may be. `None` means it is only recorded.
    pub limit: Option<f64>,
}

#[derive(Default)]
pub struct Report {
    pub facts: Vec<(String, String)>,
    pub measures: Vec<Measure>,
    /// Things that went wrong. Any entry fails the report.
    pub problems: Vec<String>,
}

impl Measure {
    fn ok(&self) -> bool {
        self.limit.is_none_or(|l| self.value <= l)
    }
}

impl Report {
    pub fn add(&mut self, m: Measure) {
        println!("  {:<46} {:>10.1} {}", m.name, m.value, m.unit);
        self.measures.push(m);
    }

    pub fn fact(&mut self, name: &str, value: impl ToString) {
        self.facts.push((name.into(), value.to_string()));
    }

    /// One line per entry, so each test can run as its own program and hand its results back.
    pub fn to_lines(&self) -> String {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        let mut s = String::new();
        for (n, v) in &self.facts {
            let _ = writeln!(s, "fact\t{}\t{}", clean(n), clean(v));
        }
        for m in &self.measures {
            let limit = m.limit.map(|l| l.to_string()).unwrap_or_default();
            let _ = writeln!(s, "measure\t{}\t{}\t{}\t{limit}", clean(&m.name), m.value, clean(&m.unit));
        }
        for p in &self.problems {
            let _ = writeln!(s, "problem\t{}", clean(p));
        }
        s
    }

    pub fn read_lines(&mut self, text: &str) {
        for line in text.lines() {
            match line.split('\t').collect::<Vec<_>>()[..] {
                ["fact", n, v] => self.facts.push((n.into(), v.into())),
                ["measure", n, v, u, l] => self.measures.push(Measure {
                    name: n.into(),
                    value: v.parse().unwrap_or(f64::NAN),
                    unit: u.into(),
                    limit: l.parse().ok(),
                }),
                ["problem", p] => self.problems.push(p.into()),
                _ => self.problems.push(format!("Unreadable result: {line}")),
            }
        }
    }

    pub fn passed(&self) -> bool {
        self.problems.is_empty() && self.measures.iter().all(Measure::ok)
    }

    pub fn markdown(&self) -> String {
        let mut s = format!("# Speed test: {}\n\n", if self.passed() { "PASS" } else { "FAIL" });
        for (name, value) in &self.facts {
            let _ = writeln!(s, "- {name}: {value}");
        }
        s.push_str("\n| Test | Result | Limit | |\n|---|---|---|---|\n");
        for m in &self.measures {
            let (limit, verdict) = match m.limit {
                Some(l) => (format!("{l} {}", m.unit), if m.ok() { "pass" } else { "**FAIL**" }),
                None => ("no limit".into(), ""),
            };
            let _ = writeln!(s, "| {} | {:.1} {} | {limit} | {verdict} |", m.name, m.value, m.unit);
        }
        for p in &self.problems {
            let _ = writeln!(s, "\n**Problem:** {p}");
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn m(value: f64, limit: Option<f64>) -> Measure { Measure { name: "Longest block".into(), value, unit: "ms".into(), limit } }

    #[test]
    fn report_fails_on_limit() {
        let mut r = Report::default();
        r.add(m(49.0, Some(50.0)));
        assert!(r.passed());
        r.add(m(51.0, Some(50.0)));
        assert!(!r.passed());
        assert!(r.markdown().contains("FAIL"));
    }
    #[test]
    fn no_limit_never_fails() {
        let mut r = Report::default();
        r.add(m(1e9, None));
        assert!(r.passed() && r.markdown().contains("no limit"));
    }
    #[test]
    fn survives_being_passed_between_programs() {
        let mut r = Report::default();
        r.fact("Processor", "Test\tchip");
        r.add(m(51.5, Some(50.0)));
        r.add(m(3.0, None));
        r.problems.push("No window".into());
        let mut back = Report::default();
        back.read_lines(&r.to_lines());
        assert_eq!(back.markdown(), r.markdown().replace('\t', " "));
    }
    #[test]
    fn broken_number_fails() {
        let mut r = Report::default();
        r.add(m(f64::NAN, Some(50.0)));
        assert!(!r.passed());
    }
}
