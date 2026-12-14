//! Comparing javac's facts with DevForge's, and the report of where they differ.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use crate::fact::{Fact, LTYPE, NAME, OUTSIDE, SKIP};

/// How the facts of one kind compared.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Stats {
    /// Both gave the same answer.
    pub agree: usize,
    /// Both answered, differently.
    pub differ: usize,
    /// Only javac answered.
    pub missing: usize,
    /// Only DevForge answered.
    pub extra: usize,
    /// javac's answer cannot be compared.
    pub skipped: usize,
}

impl Stats {
    pub fn compared(&self) -> usize {
        self.agree + self.differ + self.missing + self.extra
    }

    fn add(&mut self, other: &Self) {
        self.agree += other.agree;
        self.differ += other.differ;
        self.missing += other.missing;
        self.extra += other.extra;
        self.skipped += other.skipped;
    }
}

/// One place where DevForge does not answer as javac does.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Difference {
    pub file: String,
    pub kind: String,
    pub key: String,
    pub javac: Option<String>,
    pub native: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct Report {
    /// By kind of fact.
    pub kinds: BTreeMap<String, Stats>,
    /// In the order of file, kind and key.
    pub differences: Vec<Difference>,
}

/// Compares DevForge's facts `native` with javac's.
pub fn compare(javac: &[Fact], native: &[Fact]) -> Report {
    let mut answers: HashMap<(&str, &str, &str), &str> = HashMap::new();
    for fact in native {
        answers
            .entry((&fact.file, &fact.kind, &fact.key))
            .or_insert(&fact.value);
    }
    let mut report = Report::default();
    for fact in javac {
        let answer = answers.remove(&(fact.file.as_str(), fact.kind.as_str(), fact.key.as_str()));
        let stats = report.kinds.entry(fact.kind.clone()).or_default();
        if fact.value == SKIP {
            stats.skipped += 1;
            continue;
        }
        match answer {
            Some(answer) if answer == fact.value => stats.agree += 1,
            // A field is no local variable: DevForge says nothing of it.
            None if fact.kind == NAME && fact.value == OUTSIDE => stats.agree += 1,
            _ => {
                if answer.is_some() {
                    stats.differ += 1;
                } else {
                    stats.missing += 1;
                }
                report.differences.push(Difference {
                    file: fact.file.clone(),
                    kind: fact.kind.clone(),
                    key: fact.key.clone(),
                    javac: Some(fact.value.clone()),
                    native: answer.map(str::to_string),
                });
            }
        }
    }
    for ((file, kind, key), answer) in answers {
        report.kinds.entry(kind.to_string()).or_default().extra += 1;
        report.differences.push(Difference {
            file: file.to_string(),
            kind: kind.to_string(),
            key: key.to_string(),
            javac: None,
            native: Some(answer.to_string()),
        });
    }
    report.differences.sort();
    report
}

impl Report {
    /// Every kind together.
    pub fn total(&self) -> Stats {
        let mut total = Stats::default();
        for stats in self.kinds.values() {
            total.add(stats);
        }
        total
    }

    /// The share of the compared facts on which DevForge agrees with javac; 1 when none were.
    pub fn agreement(&self) -> f64 {
        let total = self.total();
        if total.compared() == 0 {
            1.0
        } else {
            total.agree as f64 / total.compared() as f64
        }
    }

    /// The report as text: a table by kind, then at most `limit` differences, each where it
    /// is in `texts` (the files by path) with paths shown relative to `base`.
    pub fn render(&self, texts: &HashMap<String, String>, base: &str, limit: usize) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "{:<8} {:>9} {:>8} {:>8} {:>8} {:>8}",
            "kind", "agree", "differ", "missing", "extra", "skipped"
        );
        let mut row = |name: &str, s: &Stats| {
            let _ = writeln!(
                out,
                "{name:<8} {:>9} {:>8} {:>8} {:>8} {:>8}",
                s.agree, s.differ, s.missing, s.extra, s.skipped
            );
        };
        for (kind, stats) in &self.kinds {
            row(kind, stats);
        }
        row("total", &self.total());
        let _ = writeln!(out, "agreement {:.3}%", self.agreement() * 100.0);
        for difference in self.differences.iter().take(limit) {
            let _ = writeln!(out, "{}", difference.describe(texts, base));
        }
        if self.differences.len() > limit {
            let _ = writeln!(
                out,
                "... and {} more differences",
                self.differences.len() - limit
            );
        }
        out
    }
}

impl Difference {
    /// `path:line:col kind key: javac X, DevForge Y`, offsets shown as lines and columns.
    pub fn describe(&self, texts: &HashMap<String, String>, base: &str) -> String {
        let text = texts.get(&self.file).map(String::as_str).unwrap_or("");
        let path = self
            .file
            .strip_prefix(base)
            .map(|p| p.trim_start_matches(['/', '\\']))
            .unwrap_or(&self.file);
        let offsets = self.kind == NAME || self.kind == LTYPE;
        let place = |value: &str| -> String {
            match value.parse::<usize>() {
                Ok(offset) if offsets => line_col(text, offset),
                _ => value.to_string(),
            }
        };
        let answer = |value: &Option<String>| match value {
            Some(value) if self.kind == NAME => place(value),
            Some(value) => value.clone(),
            None => "-".to_string(),
        };
        format!(
            "{path}:{} {}: javac {}, DevForge {}",
            place(&self.key),
            self.kind,
            answer(&self.javac),
            answer(&self.native)
        )
    }
}

/// `line:column` of a byte offset, both counted from 1.
pub fn line_col(text: &str, offset: usize) -> String {
    let before = text.get(..offset).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |last| last.chars().count())
        + 1;
    format!("{line}:{column}")
}

#[cfg(test)]
#[path = "compare_test.rs"]
mod tests;
