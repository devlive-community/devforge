//! What a C or C++ file has to run, read from its text, which may be half written: its main
//! function and its tests, of GoogleTest, Catch2 or doctest.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// The line of `main`, counted from 0.
    pub main: Option<usize>,
    /// The tests with their lines, named as these libraries tell CTest: `Cart.Adds`.
    pub tests: Vec<(usize, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    /// What is between the quotes.
    Text(&'a str),
    Sign(char),
}

fn is_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where the quoted text at the start of `text` ends.
fn quoted(text: &str, quote: char) -> usize {
    let mut escaped = false;
    for (at, c) in text.char_indices().skip(1) {
        if c == '\n' && !escaped {
            return at;
        }
        if c == quote && !escaped {
            return at + 1;
        }
        escaped = c == '\\' && !escaped;
    }
    text.len()
}

/// `R"x(…)x"`, after its letters.
fn raw(text: &str) -> Option<usize> {
    let open = text.find('(')?;
    let end = format!("){}\"", &text[1..open]);
    Some(text[open..].find(&end)? + open + end.len())
}

/// Where what begins at the start of `text` ends, and what it is unless a comment or a space.
fn step(text: &str) -> (usize, Option<Token<'_>>) {
    let first = text.chars().next().unwrap_or_default();
    if text.starts_with("//") {
        return (text.find('\n').unwrap_or(text.len()), None);
    }
    if text.starts_with("/*") {
        return (text.find("*/").map_or(text.len(), |at| at + 2), None);
    }
    if first == '#' {
        // What the preprocessor reads, with the lines it continues on.
        let mut end = 0;
        for line in text.split_inclusive('\n') {
            end += line.len();
            if !line.trim_end_matches(['\n', '\r']).ends_with('\\') {
                break;
            }
        }
        return (end, None);
    }
    if first == '"' {
        let end = quoted(text, '"');
        let inner = text[1..end].strip_suffix('"').unwrap_or(&text[1..end]);
        return (end, Some(Token::Text(inner)));
    }
    if first == '\'' {
        return (quoted(text, '\''), None);
    }
    if is_name(first) {
        // Digits may be separated by quotes: 1'000.
        let number = first.is_ascii_digit();
        let end = text.find(|c: char| !(is_name(c) || (number && c == '\'')));
        let end = end.unwrap_or(text.len());
        let name = &text[..end];
        if matches!(name, "R" | "LR" | "uR" | "UR" | "u8R") && text[end..].starts_with('"') {
            let length = raw(&text[end..]).unwrap_or(text.len() - end);
            return (end + length, Some(Token::Text("")));
        }
        return (end, Some(Token::Name(name)));
    }
    let sign = (!first.is_whitespace()).then_some(Token::Sign(first));
    (first.len_utf8(), sign)
}

/// Whether the parentheses that open at the start of `tokens` are followed by a body.
fn has_body(tokens: &[(usize, Token<'_>)]) -> bool {
    let mut open = 0_usize;
    let closed = tokens.iter().position(|(_, token)| {
        match token {
            Token::Sign('(') => open += 1,
            Token::Sign(')') => open -= 1,
            _ => {}
        }
        open == 0
    });
    let mut rest = closed.map_or(&[][..], |at| &tokens[at + 1..]).iter();
    rest.find_map(|(_, token)| match token {
        Token::Sign('{') => Some(true),
        Token::Sign(';' | ',' | ')' | '=') => Some(false),
        _ => None,
    })
    .unwrap_or(false)
}

pub fn read(text: &str) -> Source {
    let (mut at, mut line) = (0, 0);
    let mut tokens = Vec::new();
    while at < text.len() {
        let (length, token) = step(&text[at..]);
        tokens.extend(token.map(|token| (line, token)));
        line += text[at..at + length].matches('\n').count();
        at += length;
    }
    let mut source = Source::default();
    for (at, (line, token)) in tokens.iter().enumerate() {
        let next = |more: usize| tokens.get(at + more).map(|(_, token)| *token);
        let Token::Name(name) = token else {
            continue;
        };
        if next(1) != Some(Token::Sign('(')) {
            continue;
        }
        match (*name, next(2), next(4)) {
            (
                "TEST" | "TEST_F" | "TEST_P" | "TYPED_TEST" | "TYPED_TEST_P",
                Some(Token::Name(suite)),
                Some(Token::Name(test)),
            ) if next(3) == Some(Token::Sign(',')) => {
                source.tests.push((*line, format!("{suite}.{test}")));
            }
            ("TEST_CASE", Some(Token::Text(test)), _) if !test.is_empty() => {
                source.tests.push((*line, test.replace("\\\"", "\"")));
            }
            ("main", ..) if source.main.is_none() => {
                // `int main(`, not a call of it.
                let typed = at > 0 && matches!(tokens[at - 1].1, Token::Name(of) if of != "return");
                if typed && has_body(&tokens[at + 1..]) {
                    source.main = Some(*line);
                }
            }
            _ => {}
        }
    }
    source
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
