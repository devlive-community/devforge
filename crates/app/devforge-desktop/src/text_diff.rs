//! The edits that turn one text into another, small where they can be: a formatter mostly
//! changes whitespace, and an editor keeps its cursors best when only the whitespace around
//! them is replaced.

use std::ops::Range;

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}

/// How many bytes of whitespace `bytes` starts with.
fn spaces(bytes: &[u8]) -> usize {
    bytes.iter().take_while(|&&b| is_space(b)).count()
}

/// Edits of `old` (byte ranges, in order, not overlapping, each with what replaces it) that
/// give `new`. When the two differ only in whitespace each changed run of it is an edit of its
/// own; otherwise one edit replaces what lies between their common start and end.
pub fn text_edits(old: &str, new: &str) -> Vec<(Range<usize>, String)> {
    whitespace_edits(old, new).unwrap_or_else(|| one_edit(old, new).into_iter().collect())
}

fn whitespace_edits(old: &str, new: &str) -> Option<Vec<(Range<usize>, String)>> {
    let (a, b) = (old.as_bytes(), new.as_bytes());
    let (mut i, mut j) = (0, 0);
    let mut edits = Vec::new();
    loop {
        let (run_a, run_b) = (spaces(&a[i..]), spaces(&b[j..]));
        if a[i..i + run_a] != b[j..j + run_b] {
            // Only the part of the run that differs.
            let (x, y) = (&a[i..i + run_a], &b[j..j + run_b]);
            let head = x.iter().zip(y).take_while(|(p, q)| p == q).count();
            let tail = x[head..]
                .iter()
                .rev()
                .zip(y[head..].iter().rev())
                .take_while(|(p, q)| p == q)
                .count();
            edits.push((
                i + head..i + run_a - tail,
                new[j + head..j + run_b - tail].to_string(),
            ));
        }
        i += run_a;
        j += run_b;
        if i == a.len() && j == b.len() {
            return Some(edits);
        }
        // Both stand on something other than whitespace: it must be the same.
        let same = a[i..]
            .iter()
            .zip(&b[j..])
            .take_while(|(x, y)| x == y && !is_space(**x))
            .count();
        if same == 0 {
            return None;
        }
        i += same;
        j += same;
    }
}

/// The edit between the common start and the common end of `old` and `new`, if they differ.
fn one_edit(old: &str, new: &str) -> Option<(Range<usize>, String)> {
    if old == new {
        return None;
    }
    let mut start = old
        .bytes()
        .zip(new.bytes())
        .take_while(|(x, y)| x == y)
        .count();
    while !old.is_char_boundary(start) || !new.is_char_boundary(start) {
        start -= 1;
    }
    let mut end = old[start..]
        .bytes()
        .rev()
        .zip(new[start..].bytes().rev())
        .take_while(|(x, y)| x == y)
        .count();
    while !old.is_char_boundary(old.len() - end) || !new.is_char_boundary(new.len() - end) {
        end -= 1;
    }
    Some((
        start..old.len() - end,
        new[start..new.len() - end].to_string(),
    ))
}

#[cfg(test)]
#[path = "text_diff_test.rs"]
mod tests;
