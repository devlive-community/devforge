//! The `target` and `source` paths of `@Mapping` annotations, read from a Java file's text, as
//! the Java plugin's model does not tell where an annotation's values are.

/// Which side of a mapping a path is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Target,
    Source,
}

/// A path in the text: `start..end` is what is between its quotes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Path {
    pub side: Side,
    pub start: usize,
    pub end: usize,
}

/// A piece of Java text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token {
    Word(usize, usize),
    /// A string literal, by what is between its quotes.
    Text(usize, usize),
    Mark(u8),
}

/// The words, strings and marks of `text`, without comments.
fn tokens(text: &str) -> Vec<Token> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &text.as_bytes()[i..];
        match bytes[i] {
            b'/' if rest.starts_with(b"//") => {
                i = text[i..].find('\n').map_or(bytes.len(), |p| i + p);
            }
            b'/' if rest.starts_with(b"/*") => {
                i = text[i + 2..].find("*/").map_or(bytes.len(), |p| i + p + 4);
            }
            b'"' if rest.starts_with(b"\"\"\"") => {
                // Paths are not written as text blocks.
                i = text[i + 3..]
                    .find("\"\"\"")
                    .map_or(bytes.len(), |p| i + p + 6);
            }
            quote @ (b'"' | b'\'') => {
                let mut j = i + 1;
                while j < bytes.len() && bytes[j] != quote && bytes[j] != b'\n' {
                    j += if bytes[j] == b'\\' { 2 } else { 1 };
                }
                let j = j.min(bytes.len());
                if quote == b'"' {
                    found.push(Token::Text(i + 1, j));
                }
                i = j + usize::from(bytes.get(j) == Some(&quote));
            }
            b if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80 => {
                let end = bytes[i..]
                    .iter()
                    .position(|b| {
                        !(b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$') || *b >= 0x80)
                    })
                    .map_or(bytes.len(), |p| i + p);
                found.push(Token::Word(i, end));
                i = end;
            }
            b if b.is_ascii_whitespace() => i += 1,
            b => {
                found.push(Token::Mark(b));
                i += 1;
            }
        }
    }
    found
}

/// The paths of every `@Mapping` of `text`, in order.
pub fn paths(text: &str) -> Vec<Path> {
    // Most files have none.
    if !text.contains("Mapping") {
        return Vec::new();
    }
    let tokens = tokens(text);
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < tokens.len() {
        let begins = matches!(tokens[at], Token::Word(a, b) if &text[a..b] == "Mapping")
            && tokens[at + 1] == Token::Mark(b'(')
            && annotated(&tokens[..at]);
        at += 1;
        if !begins {
            continue;
        }
        let mut depth = 0;
        while at < tokens.len() {
            match tokens[at] {
                Token::Mark(b'(') => depth += 1,
                Token::Mark(b')') => depth -= 1,
                Token::Text(start, end) if depth == 1 && at >= 2 => {
                    let side = match (tokens[at - 2], tokens[at - 1]) {
                        (Token::Word(a, b), Token::Mark(b'=')) => match &text[a..b] {
                            "target" => Some(Side::Target),
                            "source" => Some(Side::Source),
                            _ => None,
                        },
                        _ => None,
                    };
                    // A string put together is not one path.
                    let whole = tokens.get(at + 1) != Some(&Token::Mark(b'+'));
                    if let Some(side) = side.filter(|_| whole) {
                        found.push(Path { side, start, end });
                    }
                }
                _ => {}
            }
            at += 1;
            if depth == 0 {
                break;
            }
        }
    }
    found
}

/// Whether what comes after `before` is an annotation's name: `@`, or `@org.mapstruct.`.
fn annotated(before: &[Token]) -> bool {
    let mut rest = before;
    while let [start @ .., Token::Word(..), Token::Mark(b'.')] = rest {
        rest = start;
    }
    rest.last() == Some(&Token::Mark(b'@'))
}

/// The names of the path `text[start..end]`, each with where it is.
pub fn names(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut at = start;
    for name in text[start..end].split('.') {
        found.push((at, at + name.len()));
        at += name.len() + 1;
    }
    found
}

#[cfg(test)]
#[path = "mappings_test.rs"]
mod tests;
