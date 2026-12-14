//! The records summed up: by capability, how often the providers differ and how.

use std::collections::BTreeMap;
use std::fmt::Write;

use serde_json::Value;

use crate::record::Record;

/// How often one kind of difference was seen, with the last record of it as an example.
#[derive(Debug, Clone, PartialEq)]
pub struct CategoryCount {
    pub category: String,
    pub count: usize,
    pub example: Record,
}

/// One capability's records.
#[derive(Debug, Clone, PartialEq)]
pub struct CapabilityReport {
    pub capability: String,
    pub compared: usize,
    pub differ: usize,
    /// The kinds of difference, the most common first.
    pub categories: Vec<CategoryCount>,
}

impl CapabilityReport {
    /// The share of comparisons that differ, from 0 to 1.
    #[allow(clippy::cast_precision_loss)]
    pub fn difference_rate(&self) -> f64 {
        if self.compared == 0 {
            0.0
        } else {
            self.differ as f64 / self.compared as f64
        }
    }
}

/// The records of a log, by capability.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Report {
    pub capabilities: Vec<CapabilityReport>,
}

impl Report {
    pub fn new(records: &[Record]) -> Self {
        let mut by_capability: BTreeMap<&str, Vec<&Record>> = BTreeMap::new();
        for record in records {
            by_capability
                .entry(record.capability.as_str())
                .or_default()
                .push(record);
        }
        let capabilities = by_capability
            .into_iter()
            .map(|(capability, records)| {
                let mut categories: BTreeMap<&str, CategoryCount> = BTreeMap::new();
                for record in records.iter().filter(|record| !record.same()) {
                    categories
                        .entry(record.category.as_str())
                        .and_modify(|seen| {
                            seen.count += 1;
                            seen.example = (*record).clone();
                        })
                        .or_insert_with(|| CategoryCount {
                            category: record.category.clone(),
                            count: 1,
                            example: (*record).clone(),
                        });
                }
                let mut categories: Vec<CategoryCount> = categories.into_values().collect();
                categories
                    .sort_by_key(|seen| (std::cmp::Reverse(seen.count), seen.category.clone()));
                CapabilityReport {
                    capability: capability.to_string(),
                    compared: records.len(),
                    differ: records.iter().filter(|record| !record.same()).count(),
                    categories,
                }
            })
            .collect();
        Self { capabilities }
    }

    /// All the comparisons, and how many differ.
    pub fn totals(&self) -> (usize, usize) {
        self.capabilities
            .iter()
            .fold((0, 0), |(compared, differ), c| {
                (compared + c.compared, differ + c.differ)
            })
    }

    /// The report as text: each capability with its rate, then its `top` kinds of difference,
    /// each with an example of the two answers (cut at `width` characters).
    pub fn render(&self, top: usize, width: usize) -> String {
        let mut out = String::new();
        let (compared, differ) = self.totals();
        if compared == 0 {
            out.push_str("no shadow records\n");
            return out;
        }
        let _ = writeln!(
            out,
            "{:<14} {:>9} {:>8} {:>8}",
            "capability", "compared", "differ", "rate"
        );
        for capability in &self.capabilities {
            let _ = writeln!(
                out,
                "{:<14} {:>9} {:>8} {:>7.2}%",
                capability.capability,
                capability.compared,
                capability.differ,
                capability.difference_rate() * 100.0
            );
        }
        #[allow(clippy::cast_precision_loss)]
        let rate = differ as f64 / compared as f64 * 100.0;
        let _ = writeln!(
            out,
            "{:<14} {compared:>9} {differ:>8} {rate:>7.2}%",
            "total"
        );
        for capability in self
            .capabilities
            .iter()
            .filter(|c| !c.categories.is_empty())
        {
            let _ = writeln!(out, "\n{}:", capability.capability);
            for seen in capability.categories.iter().take(top) {
                let example = &seen.example;
                let _ = writeln!(out, "  {:>6}  {}", seen.count, seen.category);
                let _ = writeln!(
                    out,
                    "          {} ({}): {}",
                    example.used,
                    example.language,
                    cut(&example.used_answer, width)
                );
                let _ = writeln!(
                    out,
                    "          {}: {}",
                    example.other,
                    cut(&example.other_answer, width)
                );
            }
        }
        out
    }
}

/// `value` as one line of JSON, cut at `width` characters.
fn cut(value: &Value, width: usize) -> String {
    let text = value.to_string();
    if text.chars().count() <= width {
        return text;
    }
    let mut short: String = text.chars().take(width.saturating_sub(1)).collect();
    short.push('…');
    short
}

#[cfg(test)]
#[path = "report_test.rs"]
mod tests;
