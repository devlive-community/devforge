//! A file cut into pieces of about forty lines for search by meaning, each ending where the code pauses: at a blank
//! line, best before a line that starts at the left margin (a new declaration).

/// The lines a piece aims for, and the most it takes.
const AIM: usize = 40;
const MOST: usize = 60;
/// A piece shorter than this joins the one before it.
const LEAST: usize = 8;

/// The pieces of `text`: first and last line (from 1) each.
pub fn pieces(text: &str) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = text.lines().collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    while start < lines.len() {
        let mut end = (start + MOST).min(lines.len());
        if end < lines.len() {
            // The best pause between half the aim and the most: after a blank line before a line
            // at the margin, else after any blank line, else at the most.
            let blank = |i: usize| lines[i].trim().is_empty();
            let margin = |i: usize| {
                lines
                    .get(i)
                    .is_some_and(|l| !l.trim().is_empty() && !l.starts_with([' ', '\t']))
            };
            let range = (start + AIM / 2)..end;
            let best = range
                .clone()
                .filter(|&i| blank(i) && margin(i + 1))
                .min_by_key(|&i| i.abs_diff(start + AIM))
                .or_else(|| {
                    range
                        .filter(|&i| blank(i))
                        .min_by_key(|&i| i.abs_diff(start + AIM))
                });
            if let Some(i) = best {
                end = i + 1;
            }
        }
        found.push((start + 1, end));
        start = end;
    }
    if found.len() > 1
        && let Some(&(first, last)) = found.last()
        && last + 1 - first < LEAST
    {
        found.pop();
        if let Some(previous) = found.last_mut() {
            previous.1 = last;
        }
    }
    found
}
