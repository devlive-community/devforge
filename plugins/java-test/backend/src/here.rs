//! The JUnit configuration of a source being edited (`produce` of the implementation
//! `tests`): on a line of a test method, that method; elsewhere in a class with tests, the
//! class; nothing in a class without tests.
//!
//! The source is read as text, not parsed: comments, strings and character literals are
//! blanked first (lines kept), then each test annotation is followed to the method it marks
//! and the braces of that method's body are counted.

use std::path::Path;

use serde_json::{Value, json};

/// Annotations that mark a JUnit test method, by simple name.
const TEST_ANNOTATIONS: [&str; 6] = [
    "Test",
    "ParameterizedTest",
    "RepeatedTest",
    "TestFactory",
    "TestTemplate",
    "Theory",
];

/// A test method: its name and its lines, counted from 0, the annotation's first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMethod {
    pub name: String,
    pub first: usize,
    pub last: usize,
}

/// The configuration for line `line` (counted from 0) of the source at `path`, its text `text`.
pub fn produce(path: &Path, text: &str, line: usize) -> Option<Value> {
    if path.extension().is_none_or(|e| e != "java") {
        return None;
    }
    let code = blank(text);
    let methods = test_methods(&code);
    if methods.is_empty() {
        return None;
    }
    let stem = path.file_stem()?.to_str()?;
    let class = match package_of(&code) {
        Some(package) => format!("{package}.{stem}"),
        None => stem.to_string(),
    };
    Some(
        match methods.iter().find(|m| (m.first..=m.last).contains(&line)) {
            Some(method) => json!({
                "name": format!("{stem}.{}", method.name),
                "options": { "scope": "method", "className": class, "methodName": method.name },
            }),
            None => json!({
                "name": stem,
                "options": { "scope": "class", "className": class },
            }),
        },
    )
}

/// `text` with comments, strings and character literals turned into spaces; line breaks stay.
pub fn blank(text: &str) -> String {
    #[derive(PartialEq)]
    enum In {
        Code,
        Line,
        Block,
        Str,
        Char,
        TextBlock,
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut state = In::Code;
    let mut i = 0;
    let keep = |c: char| if c == '\n' { '\n' } else { ' ' };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match state {
            In::Code => match (c, next) {
                ('/', Some('/')) => {
                    state = In::Line;
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                ('/', Some('*')) => {
                    state = In::Block;
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                ('"', _) if chars.get(i + 1..i + 3) == Some(&['"', '"']) => {
                    state = In::TextBlock;
                    out.push_str("   ");
                    i += 3;
                    continue;
                }
                ('"', _) => {
                    state = In::Str;
                    out.push(' ');
                }
                ('\'', _) => {
                    state = In::Char;
                    out.push(' ');
                }
                _ => out.push(c),
            },
            In::Line => {
                if c == '\n' {
                    state = In::Code;
                }
                out.push(keep(c));
            }
            In::Block => {
                if c == '*' && next == Some('/') {
                    state = In::Code;
                    out.push_str("  ");
                    i += 2;
                    continue;
                }
                out.push(keep(c));
            }
            In::Str | In::Char => {
                let end = if state == In::Str { '"' } else { '\'' };
                if c == '\\' {
                    out.push(' ');
                    if let Some(escaped) = next {
                        out.push(keep(escaped));
                    }
                    i += 2;
                    continue;
                }
                if c == end || c == '\n' {
                    state = In::Code;
                }
                out.push(keep(c));
            }
            In::TextBlock => {
                if c == '\\' {
                    out.push(' ');
                    if let Some(escaped) = next {
                        out.push(keep(escaped));
                    }
                    i += 2;
                    continue;
                }
                if chars.get(i..i + 3) == Some(&['"', '"', '"']) {
                    state = In::Code;
                    out.push_str("   ");
                    i += 3;
                    continue;
                }
                out.push(keep(c));
            }
        }
        i += 1;
    }
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// The package `code` (blanked) declares.
fn package_of(code: &str) -> Option<String> {
    let mut rest = code.trim_start();
    // Annotations of the package (`@Deprecated package a;`).
    while let Some(after) = rest.strip_prefix('@') {
        let end = after.find(|c: char| !is_word(c) && c != '.')?;
        rest = after[end..].trim_start();
        if let Some(args) = rest.strip_prefix('(') {
            rest = args.split_once(')')?.1.trim_start();
        }
    }
    let declaration = rest.strip_prefix("package")?;
    if !declaration.starts_with(char::is_whitespace) {
        return None;
    }
    let name: String = declaration
        .split(';')
        .next()?
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    (!name.is_empty()).then_some(name)
}

/// The test methods of `code` (blanked), in order.
pub fn test_methods(code: &str) -> Vec<TestMethod> {
    let line_of = |at: usize| code[..at].matches('\n').count();
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(offset) = code[from..].find('@') {
        let at = from + offset;
        from = at + 1;
        let name_end = code[at + 1..]
            .find(|c: char| !is_word(c) && c != '.')
            .map_or(code.len(), |end| at + 1 + end);
        let annotation = &code[at + 1..name_end];
        let simple = annotation.rsplit('.').next().unwrap_or_default();
        if !TEST_ANNOTATIONS.contains(&simple) {
            continue;
        }
        let Some((name, body)) = method_after(code, name_end) else {
            continue;
        };
        let Some(end) = closing_brace(code, body) else {
            continue;
        };
        found.push(TestMethod {
            name,
            first: line_of(at),
            last: line_of(end),
        });
        from = end;
    }
    found
}

/// The name of the method declared after `at` and where its body's `{` is: the first word
/// followed by `(`, past other annotations and modifiers, then the `{` after its `)`.
fn method_after(code: &str, at: usize) -> Option<(String, usize)> {
    let bytes = code.as_bytes();
    let mut i = at;
    // The annotation's own arguments.
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if bytes.get(i) == Some(&b'(') {
        i = matching(code, i, b'(', b')')? + 1;
    }
    loop {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        match bytes.get(i)? {
            b'@' => {
                i += 1;
                while i < bytes.len() && (is_word(bytes[i] as char) || bytes[i] == b'.') {
                    i += 1;
                }
                while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if bytes.get(i) == Some(&b'(') {
                    i = matching(code, i, b'(', b')')? + 1;
                }
            }
            b'{' | b';' | b'}' => return None,
            b'(' => {
                // The word before is the method's name.
                let name_end = code[..i].trim_end().len();
                let name_start = code[..name_end]
                    .rfind(|c: char| !is_word(c))
                    .map_or(0, |p| p + 1);
                let name = &code[name_start..name_end];
                if name.is_empty() {
                    return None;
                }
                let close = matching(code, i, b'(', b')')?;
                let body = close + code[close..].find(['{', ';'])?;
                return (bytes[body] == b'{').then(|| (name.to_string(), body));
            }
            _ => i += 1,
        }
    }
}

/// Where the bracket that closes the one at `open` is.
fn matching(code: &str, open: usize, left: u8, right: u8) -> Option<usize> {
    let mut depth = 0usize;
    for (i, &b) in code.as_bytes().iter().enumerate().skip(open) {
        if b == left {
            depth += 1;
        } else if b == right {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn closing_brace(code: &str, open: usize) -> Option<usize> {
    matching(code, open, b'{', b'}')
}

#[cfg(test)]
#[path = "here_test.rs"]
mod tests;
