//! Who last changed each line of a file: `git blame --porcelain` over the text as the editor
//! has it (`--contents -`), as the platform's line annotations (see the `lineAnnotator`
//! extension point).

use std::collections::HashMap;
use std::path::Path;

use devforge_base::Result;
use serde_json::{Value, json};

use crate::git::Git;

/// The commit git names lines not committed yet with.
pub const UNCOMMITTED: &str = "0000000000000000000000000000000000000000";

/// What git says of one commit in a blame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Origin {
    pub author: String,
    /// Seconds since 1970.
    pub time: i64,
    /// The author's offset from UTC, in minutes.
    pub offset: i32,
    pub summary: String,
}

/// One line of a blame: the line (from 1) and the commit that last changed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub line: u32,
    pub commit: String,
}

/// `+hhmm` / `-hhmm` in minutes.
pub fn offset_minutes(tz: &str) -> i32 {
    let (sign, digits) = match tz.as_bytes().first() {
        Some(b'-') => (-1, &tz[1..]),
        Some(b'+') => (1, &tz[1..]),
        _ => (1, tz),
    };
    let value: i32 = digits.parse().unwrap_or(0);
    sign * ((value / 100) * 60 + value % 100)
}

/// Reads `git blame --porcelain`: the lines, and what it said of each commit.
pub fn parse(output: &str) -> (Vec<Line>, HashMap<String, Origin>) {
    let mut lines = Vec::new();
    let mut origins: HashMap<String, Origin> = HashMap::new();
    let mut current: Option<String> = None;
    for row in output.lines() {
        if row.starts_with('\t') {
            continue;
        }
        let mut words = row.split(' ');
        let first = words.next().unwrap_or_default();
        if first.len() == 40 && first.bytes().all(|b| b.is_ascii_hexdigit()) {
            let _orig = words.next();
            if let Some(line) = words.next().and_then(|n| n.parse().ok()) {
                lines.push(Line {
                    line,
                    commit: first.to_string(),
                });
            }
            origins.entry(first.to_string()).or_default();
            current = Some(first.to_string());
            continue;
        }
        let Some(commit) = &current else {
            continue;
        };
        let value = row.split_once(' ').map_or("", |(_, rest)| rest);
        let origin = origins.entry(commit.clone()).or_default();
        match first {
            "author" => origin.author = value.to_string(),
            "author-time" => origin.time = value.parse().unwrap_or(0),
            "author-tz" => origin.offset = offset_minutes(value),
            "summary" => origin.summary = value.to_string(),
            _ => {}
        }
    }
    (lines, origins)
}

/// The civil date (year, month, day) of `days` since 1970-01-01.
pub fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let month = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

/// `YYYY-MM-DD` and `YYYY-MM-DD hh:mm` of `time` at `offset` minutes from UTC.
pub fn dates(time: i64, offset: i32) -> (String, String) {
    let local = time + i64::from(offset) * 60;
    let (year, month, day) = civil(local.div_euclid(86_400));
    let seconds = local.rem_euclid(86_400);
    let date = format!("{year:04}-{month:02}-{day:02}");
    let full = format!("{date} {:02}:{:02}", seconds / 3600, (seconds % 3600) / 60);
    (date, full)
}

/// The annotations of `lines`: `<date> <author>` beside each, its commit in the tooltip, the
/// commit as the key; nothing beside lines not committed yet.
pub fn annotations(lines: &[Line], origins: &HashMap<String, Origin>) -> Vec<Value> {
    lines
        .iter()
        .filter(|line| line.commit != UNCOMMITTED)
        .map(|line| {
            let origin = origins.get(&line.commit).cloned().unwrap_or_default();
            let (date, full) = dates(origin.time, origin.offset);
            let short = &line.commit[..line.commit.len().min(8)];
            json!({
                "line": line.line,
                "text": format!("{date} {}", origin.author),
                "tooltip": format!("{short} {} {full}\n{}", origin.author, origin.summary),
                "inline": format!("{}, {date} · {}", origin.author, origin.summary),
                "key": line.commit,
            })
        })
        .collect()
}

/// The repository holding `file`: the nearest folder above it with `.git`.
pub fn repository_of(file: &Path) -> Option<&Path> {
    file.ancestors()
        .skip(1)
        .find(|dir| crate::repos::is_repository(dir))
}

/// Annotates `path` with `text` as its content: `{lines}`, or `{reason}` (a message of the
/// plugin) when git does not know the file.
pub fn annotate(git: &Git, path: &Path, text: &str) -> Result<Value> {
    let Some(root) = repository_of(path) else {
        return Ok(json!({ "reason": "blame.no-repository" }));
    };
    let Ok(relative) = path.strip_prefix(root) else {
        return Ok(json!({ "reason": "blame.no-repository" }));
    };
    let relative = relative.to_string_lossy().replace('\\', "/");
    let tracked = git.run(
        root,
        &["ls-files", "--error-unmatch", "--", &relative],
        None,
    );
    if tracked.is_err() {
        return Ok(json!({ "reason": "blame.untracked" }));
    }
    if git
        .run(root, &["rev-parse", "--verify", "-q", "HEAD"], None)
        .is_err()
    {
        return Ok(json!({ "reason": "blame.no-commits" }));
    }
    let out = git.text(
        root,
        &["blame", "--porcelain", "--contents", "-", "--", &relative],
        Some(text.as_bytes()),
    )?;
    let (lines, origins) = parse(&out);
    Ok(json!({ "lines": annotations(&lines, &origins) }))
}

#[cfg(test)]
#[path = "blame_test.rs"]
mod tests;
