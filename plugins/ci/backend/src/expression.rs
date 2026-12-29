//! Expressions of GitHub Actions: `${{ needs.build.outputs.version }}`.

use devforge_json_schema::Span;

/// A name with what is asked of it: `steps.build.outputs`, each part with its place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chain {
    pub parts: Vec<(String, Span)>,
    /// Whether it is called, as `contains(…)`.
    pub called: bool,
}

/// The insides of every `${{ … }}` in `text[span]`; one not closed yet goes to its line's end.
pub fn inside(text: &str, span: Span) -> Vec<Span> {
    let mut found = Vec::new();
    let mut at = span.start;
    while let Some(open) = text.get(at..span.end).and_then(|t| t.find("${{")) {
        let start = at + open + 3;
        let rest = &text[start..span.end];
        let line = rest.find('\n').unwrap_or(rest.len());
        let closed = rest.find("}}").filter(|end| !rest[..*end].contains("${{"));
        let end = start + closed.unwrap_or(line);
        found.push(Span::new(start, end));
        at = end;
    }
    found
}

fn in_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// The names in the expression at `span`.
pub fn chains(text: &str, span: Span) -> Vec<Chain> {
    let source = text.get(span.start..span.end).unwrap_or_default();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(c) = source[at..].chars().next() {
        if c == '\'' {
            at += string(&source[at..]);
        } else if c.is_ascii_alphabetic() || c == '_' {
            let (chain, next) = chain(source, at, span.start);
            found.push(chain);
            at = next;
        } else if c.is_ascii_digit() {
            let number = |c: char| !(c.is_ascii_alphanumeric() || c == '.');
            at += source[at..].find(number).unwrap_or(source.len() - at);
        } else if c == '.' {
            // Of a value that has no name here, as in `matrix[github.job].x`.
            let rest = &source[at + 1..];
            at += 1 + rest
                .find(|c| !(in_name(c) || c == '.'))
                .unwrap_or(rest.len());
        } else {
            at += c.len_utf8();
        }
    }
    found
}

/// The length of the string `source` begins with; `''` is a quote in it.
fn string(source: &str) -> usize {
    let mut at = 1;
    while let Some(end) = source[at..].find('\'') {
        at += end + 1;
        if !source[at..].starts_with('\'') {
            return at;
        }
        at += 1;
    }
    source.len()
}

fn chain(source: &str, from: usize, base: usize) -> (Chain, usize) {
    let mut parts = Vec::new();
    let mut at = from;
    loop {
        let rest = &source[at..];
        let length = rest.find(|c| !in_name(c)).unwrap_or(rest.len());
        if length == 0 {
            break;
        }
        let place = Span::new(base + at, base + at + length);
        parts.push((rest[..length].to_string(), place));
        at += length;
        // `['name']` is another way to write `.name`.
        while source[at..].starts_with("['") {
            let quoted = string(&source[at + 1..]);
            let inner = at + 2;
            let end = (at + quoted).max(inner);
            if !source[at + 1 + quoted..].starts_with(']') {
                break;
            }
            let place = Span::new(base + inner, base + end);
            parts.push((source[inner..end].to_string(), place));
            at += quoted + 2;
        }
        if !source[at..].starts_with('.') || !source[at + 1..].starts_with(in_name) {
            break;
        }
        at += 1;
    }
    // What follows `.*` or `[…]` is of something not known here.
    while source[at..].starts_with(".*") {
        at += 2;
        let rest = &source[at..];
        at += rest
            .find(|c| !(in_name(c) || c == '.'))
            .unwrap_or(rest.len());
    }
    let called = source[at..].trim_start().starts_with('(');
    (Chain { parts, called }, at)
}

/// What is typed before `offset` of the expression that begins at `start`: the parts before the
/// last dot, and where the word at `offset` begins. Nothing inside a string.
pub fn typed(text: &str, start: usize, offset: usize) -> Option<(Vec<String>, usize)> {
    let source = text.get(start..offset)?;
    if source.matches('\'').count() % 2 == 1 {
        return None;
    }
    let from = source
        .rfind(|c| !(in_name(c) || c == '.'))
        .map_or(0, |at| at + 1);
    let written = &source[from..];
    let word = written.rfind('.').map_or(0, |at| at + 1);
    let before = written[..word].trim_end_matches('.');
    let parts = before.split('.').filter(|p| !p.is_empty());
    Some((parts.map(Into::into).collect(), start + from + word))
}

#[cfg(test)]
#[path = "expression_test.rs"]
mod tests;
