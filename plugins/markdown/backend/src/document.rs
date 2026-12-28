//! What a Markdown document is made of, as far as links, tables and tables of contents need it:
//! its lines without its code, its headings and where its links lead.

use std::collections::HashMap;
use std::ops::Range;

/// A line outside of code: where it starts, and its text without the line end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line<'a> {
    pub start: usize,
    pub text: &'a str,
}

impl Line<'_> {
    pub fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

/// The character and length of the fence `line` opens or closes, and what stands after it.
fn fence(line: &str) -> Option<(char, usize, &str)> {
    let line = line.trim_start().trim_start_matches(['>', ' ']);
    let sign = line.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = line.chars().take_while(|c| *c == sign).count();
    let rest = &line[length..];
    (length >= 3 && !(sign == '`' && rest.contains('`'))).then_some((sign, length, rest))
}

fn list_item(line: &str) -> bool {
    let line = line.trim_start();
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    match digits {
        0 => line.starts_with(['-', '*', '+']) && line[1..].starts_with([' ', '\t']),
        _ => line[digits..].starts_with([')', '.']) && line[digits + 1..].starts_with([' ', '\t']),
    }
}

/// The lines of `text` that are not code, front matter or a comment of several lines.
pub fn lines(text: &str) -> Vec<Line<'_>> {
    let mut found = Vec::new();
    let mut open: Option<(char, usize)> = None;
    let (mut start, mut blank, mut in_list, mut comment) = (0, true, false, false);
    let mut front = text.starts_with("---\n") || text.starts_with("---\r\n");
    for (number, whole) in text.split_inclusive('\n').enumerate() {
        let line = Line {
            start,
            text: whole.trim_end_matches(['\n', '\r']),
        };
        start += whole.len();
        if front {
            front = number == 0 || !matches!(line.text.trim_end(), "---" | "...");
            continue;
        }
        if let Some((sign, length)) = open {
            let closes = |(c, n, rest): (char, usize, &str)| {
                c == sign && n >= length && rest.trim().is_empty()
            };
            if fence(line.text).is_some_and(closes) {
                open = None;
            }
            continue;
        }
        if comment {
            comment = !line.text.contains("-->");
            continue;
        }
        if let Some((sign, length, _)) = fence(line.text) {
            open = Some((sign, length));
            continue;
        }
        if let Some(at) = line.text.rfind("<!--")
            && !line.text[at..].contains("-->")
        {
            comment = true;
            continue;
        }
        let empty = line.text.trim().is_empty();
        let indented = line.text.starts_with("    ") || line.text.starts_with('\t');
        if !empty && indented && blank && !in_list {
            // Code by its indentation; the next line of it is code as well.
            continue;
        }
        if !empty {
            in_list = list_item(line.text) || (in_list && line.text.starts_with([' ', '\t']));
        }
        blank = empty;
        found.push(line);
    }
    found
}

/// `line` with its code spans replaced by spaces, every byte where it was.
pub fn without_code(line: &str) -> String {
    let mut out = line.as_bytes().to_vec();
    let ticks = |from: usize| line[from..].bytes().take_while(|b| *b == b'`').count();
    let mut at = 0;
    while let Some(next) = line[at..].find('`') {
        let open = at + next;
        let length = ticks(open);
        let mut end = open + length;
        at = end;
        while let Some(next) = line[end..].find('`') {
            let close = end + next;
            let other = ticks(close);
            end = close + other;
            if other == length {
                out[open..end].fill(b' ');
                at = end;
                break;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| line.to_string())
}

/// A heading.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heading {
    /// 1 to 6.
    pub level: usize,
    /// As written, without the signs around it.
    pub text: String,
    /// What a link calls it: `getting-started`.
    pub name: String,
    pub span: Range<usize>,
}

/// `text` with its links and pictures as their words.
pub fn plain(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(open) = rest.find('[') {
        let Some((words, after)) = rest[open + 1..].split_once("](") else {
            break;
        };
        let Some(close) = after.find(')') else {
            break;
        };
        out.push_str(rest[..open].trim_end_matches('!'));
        out.push_str(words);
        rest = &after[close + 1..];
    }
    out + rest
}

/// The name a heading is linked by, as code hosts make it.
fn name_of(text: &str) -> String {
    let kept = |c: &char| c.is_alphanumeric() || matches!(c, '-' | '_' | ' ');
    let text = plain(text).trim().to_lowercase();
    text.chars()
        .filter(kept)
        .collect::<String>()
        .replace(' ', "-")
}

/// The headings of `text`, in order.
pub fn headings(text: &str) -> Vec<Heading> {
    let mut found: Vec<Heading> = Vec::new();
    let mut used: HashMap<String, usize> = HashMap::new();
    let mut add = |level: usize, written: &str, span: Range<usize>| {
        let mut written = written.trim();
        let mut own = None;
        // A name given by hand: `## Start {#begin}`.
        if let Some((before, id)) = written.strip_suffix('}').and_then(|w| w.rsplit_once("{#")) {
            written = before.trim_end();
            own = Some(id.trim().to_string());
        }
        let name = own.unwrap_or_else(|| {
            let name = name_of(written);
            let times = used.entry(name.clone()).or_insert(0);
            *times += 1;
            match *times {
                1 => name,
                n => format!("{name}-{}", n - 1),
            }
        });
        found.push(Heading {
            level,
            text: written.to_string(),
            name,
            span,
        });
    };
    let mut previous: Option<Line<'_>> = None;
    for line in lines(text) {
        let trimmed = line.text.trim();
        let level = trimmed.chars().take_while(|c| *c == '#').count();
        let rest = &trimmed[level..];
        let marked = (1..=6).contains(&level) && (rest.is_empty() || rest.starts_with([' ', '\t']));
        let underline = |sign: char| !trimmed.is_empty() && trimmed.chars().all(|c| c == sign);
        if marked {
            let closed = rest.trim_end().trim_end_matches('#');
            let rest = if closed.is_empty() || closed.ends_with([' ', '\t']) {
                closed
            } else {
                rest
            };
            add(level, rest, line.start..line.end());
            previous = None;
            continue;
        }
        if let Some(above) = previous
            && (underline('=') || underline('-'))
            && above.end() < line.start
            && !text[above.end()..line.start]
                .trim_matches('\r')
                .starts_with("\n\n")
        {
            let level = if underline('=') { 1 } else { 2 };
            add(level, above.text, above.start..line.end());
            previous = None;
            continue;
        }
        let paragraph = !trimmed.is_empty()
            && !list_item(line.text)
            && !trimmed.starts_with(['|', '>', '<'])
            && !underline('-');
        previous = paragraph.then_some(line);
    }
    found
}

/// The names links in a document may use besides its headings: `<a id="x">`, `<h2 id="x">`.
pub fn ids(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for attribute in [" id=", " name="] {
        for (at, _) in text.match_indices(attribute) {
            let rest = &text[at + attribute.len()..];
            let Some(quote) = rest.chars().next().filter(|c| matches!(c, '"' | '\'')) else {
                continue;
            };
            if let Some((id, _)) = rest[1..].split_once(quote) {
                found.push(id.to_string());
            }
        }
    }
    found
}

/// Where the target that begins at `at` in `line` ends, and where it really starts (after `<`).
fn target(line: &str, at: usize) -> Range<usize> {
    let rest = &line[at..];
    let start = at + rest.len() - rest.trim_start().len();
    let rest = &line[start..];
    if rest.starts_with('<') {
        let end = rest.find('>').unwrap_or(rest.len());
        return start + 1..start + end.max(1);
    }
    let mut depth = 0;
    let mut end = rest.len();
    let mut escaped = false;
    for (i, c) in rest.char_indices() {
        match c {
            _ if escaped => {
                escaped = false;
                continue;
            }
            '\\' => escaped = true,
            '(' => depth += 1,
            ')' if depth == 0 => {
                end = i;
                break;
            }
            ')' => depth -= 1,
            c if c.is_whitespace() => {
                end = i;
                break;
            }
            _ => {}
        }
    }
    start..start + end
}

/// Where the targets of the links and pictures of `text` stand.
pub fn links(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    for line in lines(text) {
        let shown = without_code(line.text);
        for (at, _) in shown.match_indices("](") {
            if shown[..at].ends_with('\\') {
                continue;
            }
            let span = target(&shown, at + 2);
            found.push(line.start + span.start..line.start + span.end);
        }
        // `[name]: target`, but not a footnote.
        let trimmed = shown.trim_start();
        if trimmed.starts_with('[')
            && !trimmed.starts_with("[^")
            && let Some(at) = shown.find("]:")
            && !shown[..at].contains("](")
        {
            let span = target(&shown, at + 2);
            found.push(line.start + span.start..line.start + span.end);
        }
    }
    found.retain(|span| !span.is_empty());
    found
}

#[cfg(test)]
#[path = "document_test.rs"]
mod tests;
