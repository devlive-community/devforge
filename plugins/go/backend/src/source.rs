//! What a Go file has to run, read from its text, which may be half written: its main function
//! and its tests, which are declared at the start of a line.

/// What tests are called: what each kind's name starts with.
const KINDS: &[&str] = &["Test", "Fuzz", "Example", "Benchmark"];

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Source {
    pub package: String,
    /// The line of `func main()`, counted from 0.
    pub main: Option<usize>,
    /// The tests with their lines.
    pub tests: Vec<(usize, String)>,
}

/// The name and what follows it, of a function declared by `line`.
fn function(line: &str) -> Option<(&str, &str)> {
    let rest = line.strip_prefix("func")?;
    let name = rest.trim_start();
    if name.len() == rest.len() {
        return None;
    }
    let end = name.find(|c: char| !(c.is_alphanumeric() || c == '_'))?;
    let after = name[end..].trim_start();
    (end > 0 && after.starts_with('(')).then(|| (&name[..end], after))
}

/// Whether `go test` takes the function `name` for a test.
fn is_test(name: &str) -> bool {
    name != "TestMain"
        && KINDS.iter().any(|kind| {
            name.strip_prefix(kind)
                .is_some_and(|rest| !rest.starts_with(char::is_lowercase))
        })
}

/// Follows `line` to where it leaves off: in a comment (`*`), a raw string (`` ` ``) or neither.
fn follow(line: &str, mut inside: Option<char>) -> Option<char> {
    let mut at = 0;
    while let Some(c) = line[at..].chars().next() {
        let rest = &line[at..];
        at += c.len_utf8();
        match (inside, c) {
            (Some('*'), '*') if rest.starts_with("*/") => {
                inside = None;
                at += 1;
            }
            (Some('`'), '`') => inside = None,
            (Some(_), _) => {}
            (None, '/') if rest.starts_with("//") => return None,
            (None, '/') if rest.starts_with("/*") => {
                inside = Some('*');
                at += 1;
            }
            (None, '`') => inside = Some('`'),
            (None, '"' | '\'') => {
                // To its end, which is on this line.
                let mut escaped = false;
                let end = line[at..].char_indices().find(|(_, next)| {
                    let ends = !escaped && *next == c;
                    escaped = *next == '\\' && !escaped;
                    ends
                });
                at = end.map_or(line.len(), |(end, _)| at + end + 1);
            }
            (None, _) => {}
        }
    }
    inside
}

pub fn read(text: &str) -> Source {
    let mut source = Source::default();
    let mut inside = None;
    for (number, line) in text.lines().enumerate() {
        if inside.is_none() {
            if let Some(name) = line.strip_prefix("package ")
                && source.package.is_empty()
            {
                let end = |c: char| !(c.is_alphanumeric() || c == '_');
                let name = name.trim_start().split(end).next();
                source.package = name.unwrap_or_default().into();
            }
            match function(line) {
                Some(("main", after)) if source.main.is_none() => {
                    let none = after[1..].trim_start().starts_with(')');
                    source.main = none.then_some(number);
                }
                Some((name, _)) if is_test(name) => source.tests.push((number, name.into())),
                _ => {}
            }
        }
        inside = follow(line, inside);
    }
    source
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
