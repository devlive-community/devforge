//! What a Rust file has to run, read from its text, which may be half written: its main function
//! and its tests, with the modules around them.

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Source {
    /// The line of `fn main`, counted from 0.
    pub main: Option<usize>,
    /// The tests with their lines, named from the file: `tests::adds`. One that stands for
    /// several, each with values of its own, ends with `::`, as they are in a module.
    pub tests: Vec<(usize, String)>,
    /// The modules with tests in them, written here, with their lines: `tests`.
    pub suites: Vec<(usize, String)>,
    /// The modules that other files hold: `mod shop;`.
    pub modules: Vec<Module>,
}

/// A module that another file holds.
#[derive(Debug, PartialEq, Eq)]
pub struct Module {
    pub line: usize,
    /// The modules around it in this file, and its own name last.
    pub names: Vec<String>,
    /// Where `#[path = "…"]` says it is.
    pub path: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Token<'a> {
    Name(&'a str),
    Text(&'a str),
    Sign(char),
}

/// Where what begins at the start of `text` ends, and whether it is code: a comment, a string, a
/// text, a name or a sign.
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
        let end = quoted(text);
        let inner = text.get(1..end - 1).unwrap_or_default();
        return (end, Some(Token::Text(inner)));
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

/// What the attributes before an item say of it.
#[derive(Debug, Default)]
struct Attributes {
    test: bool,
    /// Whether the test runs once for each of several values.
    several: bool,
    path: Option<String>,
}

impl Attributes {
    /// Takes in the tokens of one: `test`, `tokio::test(…)`, `path = "…"`.
    fn add(&mut self, attribute: &[(usize, Token<'_>)]) {
        let names: Vec<&str> = attribute
            .iter()
            .map_while(|(_, token)| match token {
                Token::Name(name) => Some(*name),
                Token::Sign(':') => Some(""),
                _ => None,
            })
            .filter(|name| !name.is_empty())
            .collect();
        match names.last().copied() {
            Some("test" | "rstest" | "quickcheck") => self.test = true,
            Some("test_case") => (self.test, self.several) = (true, true),
            Some("path") => {
                self.path = attribute.iter().find_map(|(_, token)| match token {
                    Token::Text(path) => Some((*path).to_string()),
                    _ => None,
                });
            }
            _ => {}
        }
        // `#[case(1)]`, `#[case::empty("")]`
        self.several |= names.first() == Some(&"case");
    }
}

/// Whether the parameters of the function whose tokens these are take several values:
/// `#[values(1, 2)] count: u32`.
fn takes_values(function: &[(usize, Token<'_>)]) -> bool {
    function
        .iter()
        .take_while(|(_, token)| *token != Token::Sign('{'))
        .any(|(_, token)| *token == Token::Name("values"))
}

/// What braces are around: how deep they are, and the module they are of. Those of a macro,
/// such as `proptest! { … }`, are of none.
type Around<'a> = (usize, Option<(usize, &'a str)>);

fn path(around: &[Around<'_>], name: &str) -> Vec<String> {
    let modules = around.iter().filter_map(|(_, module)| *module);
    modules
        .map(|(_, module)| module)
        .chain([name])
        .map(str::to_string)
        .collect()
}

pub fn read(text: &str) -> Source {
    let tokens = tokens(text);
    let mut source = Source::default();
    let mut around: Vec<Around<'_>> = Vec::new();
    let (mut depth, mut at) = (0_usize, 0);
    let mut attributes = Attributes::default();
    while let Some((line, token)) = tokens.get(at).copied() {
        let next = |more: usize| tokens.get(at + more).map(|(_, token)| *token);
        // Not within a function.
        let outside = around.last().map_or(0, |(depth, _)| *depth) == depth;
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
                attributes.add(&tokens[at + 2..end]);
                at = end + 1;
                continue;
            }
            (Token::Name("mod"), Some(Token::Name(name)), Some(Token::Sign('{'))) => {
                attributes = Attributes::default();
                depth += 1;
                around.push((depth, Some((line, name))));
                at += 3;
                continue;
            }
            (Token::Name(_), Some(Token::Sign('!')), Some(Token::Sign('{'))) if outside => {
                depth += 1;
                around.push((depth, None));
                at += 3;
                continue;
            }
            (Token::Name("mod"), Some(Token::Name(name)), Some(Token::Sign(';'))) if outside => {
                source.modules.push(Module {
                    line,
                    names: path(&around, name),
                    path: std::mem::take(&mut attributes).path,
                });
            }
            (Token::Name("fn"), Some(Token::Name(name)), _) => {
                let attributes = std::mem::take(&mut attributes);
                if outside && attributes.test {
                    let several = attributes.several || takes_values(&tokens[at..]);
                    let end = if several { "::" } else { "" };
                    let test = path(&around, name).join("::") + end;
                    source.tests.push((line, test));
                    let mut names = Vec::new();
                    for (line, name) in around.iter().filter_map(|(_, module)| *module) {
                        names.push(name);
                        let suite = (line, names.join("::"));
                        if !source.suites.contains(&suite) {
                            source.suites.push(suite);
                        }
                    }
                } else if name == "main" && depth == 0 {
                    source.main = Some(line);
                }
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
