//! Tables with their columns aligned.

use std::ops::Range;

use crate::document::{Line, lines};

/// How a column is set, as its delimiter says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    None,
    Left,
    Center,
    Right,
}

/// How many columns of a fixed-width font `text` takes: characters of Chinese, Japanese and
/// Korean and pictures take two, marks put on another character none.
pub fn width(text: &str) -> usize {
    text.chars()
        .map(|c| match u32::from(c) {
            0x0300..=0x036F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F => 0,
            0x1100..=0x115F
            | 0x2E80..=0x303E
            | 0x3041..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE30..=0xFE6F
            | 0xFF00..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1F64F
            | 0x1F680..=0x1F6FF
            | 0x1F900..=0x1FAFF
            | 0x20000..=0x3FFFD => 2,
            _ => 1,
        })
        .sum()
}

/// The cells of a row; `None` for a line without a `|`.
fn cells(line: &str) -> Option<Vec<&str>> {
    let line = line.trim();
    let mut found = Vec::new();
    let (mut start, mut escaped, mut any) = (0, false, false);
    for (i, c) in line.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '|' => {
                any = true;
                // The one before the first cell.
                if i > 0 {
                    found.push(line[start..i].trim());
                }
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < line.len() {
        found.push(line[start..].trim());
    }
    any.then_some(found)
}

/// What the row of delimiters says of each column.
fn sides(line: &str) -> Option<Vec<Side>> {
    cells(line)?
        .into_iter()
        .map(|cell| {
            let (left, right) = (cell.starts_with(':'), cell.ends_with(':'));
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            (!dashes.is_empty() && dashes.chars().all(|c| c == '-')).then_some(
                match (left, right) {
                    (true, true) => Side::Center,
                    (true, false) => Side::Left,
                    (false, true) => Side::Right,
                    (false, false) => Side::None,
                },
            )
        })
        .collect()
}

fn aligned(rows: &[Vec<&str>], sides: &[Side], indent: &str, end: &str) -> String {
    let columns = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(sides.len());
    let side = |i: usize| sides.get(i).copied().unwrap_or(Side::None);
    let widths: Vec<usize> = (0..columns)
        .map(|i| {
            let longest = rows
                .iter()
                .filter_map(|row| row.get(i))
                .map(|cell| width(cell));
            longest.max().unwrap_or(0).max(3)
        })
        .collect();
    let line = |cells: Vec<String>| format!("{indent}| {} |", cells.join(" | "));
    let row = |row: &Vec<&str>, count: usize| {
        let set = |i: usize| {
            let cell = row.get(i).copied().unwrap_or("");
            let room = widths[i] - width(cell);
            let before = match side(i) {
                Side::Right => room,
                Side::Center => room / 2,
                Side::Left | Side::None => 0,
            };
            format!("{}{cell}{}", " ".repeat(before), " ".repeat(room - before))
        };
        line((0..count.max(row.len())).map(set).collect())
    };
    let delimiters = (0..sides.len()).map(|i| match side(i) {
        Side::None => "-".repeat(widths[i]),
        Side::Left => format!(":{}", "-".repeat(widths[i] - 1)),
        Side::Right => format!("{}:", "-".repeat(widths[i] - 1)),
        Side::Center => format!(":{}:", "-".repeat(widths[i] - 2)),
    });
    let mut out = vec![row(&rows[0], sides.len()), line(delimiters.collect())];
    out.extend(rows[1..].iter().map(|cells| row(cells, sides.len())));
    out.join(end)
}

/// The tables of `text`: where each stands, and how it looks aligned.
pub fn tables(text: &str) -> Vec<(Range<usize>, String)> {
    let lines = lines(text);
    let next =
        |a: &Line<'_>, b: &Line<'_>| matches!(text.get(a.end()..b.start), Some("\n" | "\r\n"));
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < lines.len() {
        let (head, below) = (&lines[at], &lines[at + 1]);
        let table = cells(head.text)
            .zip(sides(below.text))
            .filter(|(cells, sides)| cells.len() == sides.len() && next(head, below));
        let Some((first, sides)) = table else {
            at += 1;
            continue;
        };
        let mut rows = vec![first];
        let mut last = at + 1;
        while let Some(line) = lines.get(last + 1)
            && next(&lines[last], line)
            && let Some(row) = cells(line.text)
        {
            rows.push(row);
            last += 1;
        }
        let indent = &head.text[..head.text.len() - head.text.trim_start().len()];
        let end = &text[head.end()..below.start];
        found.push((
            head.start..lines[last].end(),
            aligned(&rows, &sides, indent, end),
        ));
        at = last + 1;
    }
    found
}

#[cfg(test)]
#[path = "tables_test.rs"]
mod tests;
