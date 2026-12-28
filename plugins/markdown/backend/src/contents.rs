//! The table of contents of a document, between two comments that find it again.

use std::ops::Range;

use crate::document::{headings, plain};

const START: &str = "<!-- toc -->";
const END: &str = "<!-- tocstop -->";

/// Where the table of contents of `text` stands, its comments with it.
pub fn place(text: &str) -> Option<Range<usize>> {
    // On lines of their own and outside of code.
    let mut lines = crate::document::lines(text).into_iter();
    let start = lines.find(|line| line.text.trim() == START)?;
    let end = lines.find(|line| line.text.trim() == END)?;
    Some(start.start..end.end())
}

/// The table of contents of `text` as it is to stand at `place`: the headings after it, without
/// a title of the whole document.
pub fn table(text: &str, place: &Range<usize>) -> String {
    let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let listed: Vec<_> = headings(text)
        .into_iter()
        .filter(|h| h.span.start >= place.end && h.level > 1)
        .collect();
    let top = listed.iter().map(|h| h.level).min().unwrap_or(2);
    let mut out = format!("{START}{end}{end}");
    for heading in &listed {
        let text = plain(&heading.text).replace('[', "\\[").replace(']', "\\]");
        let indent = "  ".repeat(heading.level - top);
        out.push_str(&format!("{indent}- [{text}](#{}){end}", heading.name));
    }
    if !listed.is_empty() {
        out.push_str(end);
    }
    out + END
}

#[cfg(test)]
#[path = "contents_test.rs"]
mod tests;
