//! The recipes of a justfile, read without running just.

use crate::{Entry, Parameter};

/// Statements that begin like a recipe.
const STATEMENTS: &[&str] = &["set", "import", "mod", "export", "unexport", "alias"];

/// Splits the head of a recipe (`name a b='c'`) at the blanks outside strings and brackets, up
/// to its colon; `None` for a line that is no recipe.
fn head(line: &str) -> Option<Vec<String>> {
    let mut words = vec![String::new()];
    let mut quote: Option<char> = None;
    let mut depth = 0usize;
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        let last = words.last_mut()?;
        match (quote, c) {
            (Some(open), _) => {
                last.push(c);
                if c == open {
                    quote = None;
                }
            }
            (None, '"' | '\'' | '`') => {
                quote = Some(c);
                last.push(c);
            }
            (None, '#') => return None,
            (None, ':') if depth == 0 => {
                // `name := value` is a variable.
                return (chars.peek() != Some(&'=')).then(|| {
                    words.retain(|word| !word.is_empty());
                    words
                });
            }
            (None, c) if c.is_whitespace() && depth == 0 => {
                if !last.is_empty() {
                    words.push(String::new());
                }
            }
            (None, _) => {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                last.push(c);
            }
        }
    }
    None
}

fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn parameter(word: &str) -> Option<Parameter> {
    let (sign, rest) = match word.chars().next()? {
        sign @ ('+' | '*') => (Some(sign), &word[1..]),
        _ => (None, word),
    };
    let rest = rest.trim_start_matches('$');
    let (name, default) = match rest.split_once('=') {
        Some((name, _)) => (name, true),
        None => (rest, false),
    };
    is_name(name).then(|| Parameter {
        name: name.to_string(),
        required: !default && sign != Some('*'),
    })
}

/// The text of a `[doc('…')]` attribute.
fn doc(attributes: &str) -> Option<String> {
    let inner = attributes.split_once("doc(")?.1;
    let quote = inner.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    inner[1..]
        .split_once(quote)
        .map(|(text, _)| text.to_string())
}

/// The recipes, in order; private ones are not `listed`.
pub fn recipes(text: &str) -> Vec<Entry> {
    let mut found: Vec<Entry> = Vec::new();
    let mut comment: Option<String> = None;
    let mut attributes = String::new();
    for (number, line) in text.lines().enumerate() {
        if line.starts_with([' ', '\t']) {
            continue;
        }
        if let Some(said) = line.strip_prefix('#') {
            comment = Some(said.trim().to_string()).filter(|said| !said.is_empty());
            continue;
        }
        if line.starts_with('[') {
            attributes.push_str(line);
            continue;
        }
        let (above, with) = (comment.take(), std::mem::take(&mut attributes));
        let Some(words) = head(line) else {
            continue;
        };
        let mut words = words.iter();
        let Some(name) = words.next().map(|name| name.trim_start_matches('@')) else {
            continue;
        };
        let parameters: Option<Vec<Parameter>> = words.map(|word| parameter(word)).collect();
        let Some(parameters) = parameters.filter(|_| is_name(name)) else {
            continue;
        };
        if STATEMENTS.contains(&name) && !parameters.is_empty() {
            continue;
        }
        found.push(Entry {
            name: name.to_string(),
            line: number,
            about: doc(&with).or(above),
            parameters,
            listed: !name.starts_with('_') && !with.contains("private"),
            ..Entry::default()
        });
    }
    found
}

#[cfg(test)]
#[path = "just_test.rs"]
mod tests;
