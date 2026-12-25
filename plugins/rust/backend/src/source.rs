//! What a Rust file has to run, read from its text, which may be half written: its main function
//! and its tests, with the modules around them.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// The line of `fn main`, counted from 0.
    pub main: Option<usize>,
    /// The tests with their lines, named from the file: `tests::adds`.
    pub tests: Vec<(usize, String)>,
    /// The modules that other files hold: `mod shop;`.
    pub modules: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Sign(char),
}

/// Where what begins at the start of `text` ends, and whether it is code: a comment, a string, a
/// name or a sign.
fn step(text: &str) -> (usize, Option<Token<'_>>) {
    let first = text.chars().next().unwrap_or_default();
    if text.starts_with("//") {
        return (text.find('\n').unwrap_or(text.len()), None);
    }
    if text.starts_with("/*") {
        return (comment(text), None);
    }
    if let Some(end) = raw_string(text) {
        return (end, None);
    }
    if first == '"' {
        return (quoted(text), None);
    }
    if first == '\'' {
        return (character(text), None);
    }
    if first.is_alphanumeric() || first == '_' {
        let end = text.find(|c: char| !(c.is_alphanumeric() || c == '_'));
        let end = end.unwrap_or(text.len());
        return (end, Some(Token::Name(&text[..end])));
    }
    let sign = (!first.is_whitespace()).then_some(Token::Sign(first));
    (first.len_utf8(), sign)
}

/// Comments of blocks hold others.
fn comment(text: &str) -> usize {
    let (mut depth, mut at) = (0_usize, 0);
    while at < text.len() {
        let rest = &text[at..];
        if rest.starts_with("/*") {
            depth += 1;
            at += 2;
        } else if rest.starts_with("*/") {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
    text.len()
}

/// `r"…"`, `br#"…"#` and the like.
fn raw_string(text: &str) -> Option<usize> {
    let letters = text.find(|c: char| !c.is_ascii_alphabetic())?;
    if !matches!(&text[..letters], "r" | "br" | "cr") {
        return None;
    }
    let marks = text[letters..].len() - text[letters..].trim_start_matches('#').len();
    let start = letters + marks;
    if !text[start..].starts_with('"') {
        return None;
    }
    let end = format!("\"{}", "#".repeat(marks));
    let found = text[start + 1..].find(&end);
    Some(found.map_or(text.len(), |found| start + 1 + found + end.len()))
}

fn quoted(text: &str) -> usize {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        if c == '"' && !escaped {
            return at + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    text.len()
}

/// `'a'` or `'\n'`; of a lifetime only the quote.
fn character(text: &str) -> usize {
    let mut chars = text.char_indices().skip(1);
    match chars.next() {
        Some((_, '\\')) => {
            chars.next();
            chars
                .take_while(|(_, c)| *c != '\n')
                .find(|(_, c)| *c == '\'')
                .map_or(1, |(at, _)| at + 1)
        }
        Some(_) => match chars.next() {
            Some((at, '\'')) => at + 1,
            _ => 1,
        },
        None => 1,
    }
}

fn tokens(text: &str) -> Vec<(usize, Token<'_>)> {
    let (mut at, mut line) = (0, 0);
    let mut tokens = Vec::new();
    while at < text.len() {
        let (length, token) = step(&text[at..]);
        if let Some(token) = token {
            tokens.push((line, token));
        }
        line += text[at..at + length].matches('\n').count();
        at += length;
    }
    tokens
}

/// Whether the attribute with these tokens makes a test: `test`, `tokio::test(…)`.
fn makes_test(attribute: &[(usize, Token<'_>)]) -> bool {
    let path = attribute
        .iter()
        .map(|(_, token)| *token)
        .take_while(|token| matches!(token, Token::Name(_) | Token::Sign(':')));
    path.last() == Some(Token::Name("test"))
}

pub fn read(text: &str) -> Source {
    let tokens = tokens(text);
    let mut source = Source::default();
    // The modules around, with how deep their braces are.
    let mut around: Vec<(usize, &str)> = Vec::new();
    let (mut depth, mut at, mut test) = (0_usize, 0, false);
    while let Some((line, token)) = tokens.get(at).copied() {
        let next = |more: usize| tokens.get(at + more).map(|(_, token)| *token);
        match (token, next(1), next(2)) {
            (Token::Sign('#'), Some(Token::Sign('[')), _) => {
                let mut open = 0_usize;
                let length = tokens[at + 1..].iter().position(|(_, token)| {
                    match token {
                        Token::Sign('[') => open += 1,
                        Token::Sign(']') => open -= 1,
                        _ => {}
                    }
                    open == 0
                });
                let end = length.map_or(tokens.len(), |length| at + 1 + length);
                test |= makes_test(&tokens[at + 2..end]);
                at = end + 1;
                continue;
            }
            (Token::Name("mod"), Some(Token::Name(name)), Some(Token::Sign('{'))) => {
                depth += 1;
                around.push((depth, name));
                at += 3;
                continue;
            }
            (Token::Name("mod"), Some(Token::Name(name)), Some(Token::Sign(';'))) if depth == 0 => {
                source.modules.push(name.into());
            }
            (Token::Name("fn"), Some(Token::Name(name)), _) => {
                // Not one within another function.
                if around.last().map_or(0, |(depth, _)| *depth) == depth {
                    if std::mem::take(&mut test) {
                        let mut path: Vec<&str> = around.iter().map(|(_, name)| *name).collect();
                        path.push(name);
                        source.tests.push((line, path.join("::")));
                    } else if name == "main" && depth == 0 {
                        source.main = Some(line);
                    }
                }
                test = false;
            }
            (Token::Sign('{'), ..) => depth += 1,
            (Token::Sign('}'), ..) => {
                around.retain(|(of, _)| *of != depth);
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        at += 1;
    }
    source
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
