//! What a Python file has to run, read from its text, which may be half written: its
//! `if __name__ == "__main__"` and its tests. Only the start of each statement is looked at,
//! with strings, comments and brackets followed across lines.

use std::path::Path;

/// A class with tests, or a test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    /// Counted from 0.
    pub line: usize,
    /// The classes around it and its own name.
    pub names: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Source {
    /// The line of `if __name__ == "__main__"`, counted from 0.
    pub main: Option<usize>,
    /// The classes with tests and the tests, in the order of the file.
    pub tests: Vec<Test>,
}

/// Something with a body: whether tests are looked for in it.
struct Block {
    indent: usize,
    name: String,
    tests: bool,
}

/// Where a line leaves off.
#[derive(Default)]
struct Reading {
    /// The quotes of the string that goes on.
    string: Option<&'static str>,
    /// Open brackets.
    depth: usize,
    /// Whether the line ends with a backslash.
    joined: bool,
}

impl Reading {
    /// Whether the next line starts a statement.
    fn at_start(&self) -> bool {
        self.string.is_none() && self.depth == 0 && !self.joined
    }

    fn read(&mut self, line: &str) {
        self.joined = false;
        let mut at = 0;
        while let Some(c) = line[at..].chars().next() {
            let rest = &line[at..];
            if let Some(quotes) = self.string {
                if rest.starts_with(quotes) {
                    self.string = None;
                    at += quotes.len();
                } else if c == '\\' {
                    at += 1 + rest[1..].chars().next().map_or(0, char::len_utf8);
                } else {
                    at += c.len_utf8();
                }
                continue;
            }
            match c {
                '#' => return,
                '"' | '\'' => {
                    let quotes = ["\"\"\"", "'''", "\"", "'"]
                        .into_iter()
                        .find(|quotes| rest.starts_with(quotes))
                        .unwrap_or("\"");
                    self.string = Some(quotes);
                    at += quotes.len();
                    continue;
                }
                '(' | '[' | '{' => self.depth += 1,
                ')' | ']' | '}' => self.depth = self.depth.saturating_sub(1),
                '\\' if rest.len() == 1 => self.joined = true,
                _ => {}
            }
            at += c.len_utf8();
        }
        // A string in single quotes ends with its line unless a backslash joins the next.
        if self.string.is_some_and(|quotes| quotes.len() == 1) && !line.ends_with('\\') {
            self.string = None;
        }
    }
}

/// The name after the keyword `word` that `statement` starts with, and what follows the name.
fn named<'a>(statement: &'a str, word: &str) -> Option<(&'a str, &'a str)> {
    let rest = statement.strip_prefix(word)?;
    let name = rest.trim_start();
    if name.len() == rest.len() {
        return None;
    }
    let end = name
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(name.len());
    (end > 0).then(|| name.split_at(end))
}

fn is_main(statement: &str) -> bool {
    let Some(rest) = statement.strip_prefix("if") else {
        return false;
    };
    let plain: String = rest
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '(' | ')'))
        .collect();
    ["__name__==\"__main__\":", "__name__=='__main__':"]
        .iter()
        .any(|main| plain.starts_with(main))
}

/// Whether pytest takes the file at `path` for one of tests.
fn is_test_file(path: &Path) -> bool {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    stem.starts_with("test_") || stem.ends_with("_test")
}

/// What the file at `path`, whose text is `text`, has to run.
pub fn read(path: &Path, text: &str) -> Source {
    let mut source = Source::default();
    let by_name = is_test_file(path);
    let mut blocks: Vec<Block> = Vec::new();
    let mut reading = Reading::default();
    for (number, line) in text.lines().enumerate() {
        let statement = line.trim_start();
        if reading.at_start() && !statement.is_empty() && !statement.starts_with('#') {
            let indent = line.len() - statement.len();
            while blocks.last().is_some_and(|block| block.indent >= indent) {
                blocks.pop();
            }
            if indent == 0 && source.main.is_none() && is_main(statement) {
                source.main = Some(number);
            }
            let inside = blocks.iter().all(|block| block.tests);
            let names = |name: &str| -> Vec<String> {
                let around = blocks.iter().map(|block| block.name.clone());
                around.chain([name.to_string()]).collect()
            };
            let function = statement
                .strip_prefix("async")
                .map_or(statement, str::trim_start);
            if let Some((name, after)) = named(statement, "class") {
                let bases = after.split(':').next().unwrap_or_default();
                let tests =
                    inside && (bases.contains("TestCase") || by_name && name.starts_with("Test"));
                if tests {
                    source.tests.push(Test {
                        line: number,
                        names: names(name),
                    });
                }
                blocks.push(Block {
                    indent,
                    name: name.into(),
                    tests,
                });
            } else if let Some((name, _)) = named(function, "def") {
                if name.starts_with("test") && inside && (by_name || !blocks.is_empty()) {
                    source.tests.push(Test {
                        line: number,
                        names: names(name),
                    });
                }
                blocks.push(Block {
                    indent,
                    name: name.into(),
                    tests: false,
                });
            }
        }
        reading.read(line);
    }
    // A class is there for the tests in it.
    let with_tests: Vec<bool> = source
        .tests
        .iter()
        .enumerate()
        .map(|(at, test)| {
            let within = |other: &Test| {
                other.names.len() > test.names.len() && other.names.starts_with(&test.names)
            };
            let is_class = !test
                .names
                .last()
                .is_some_and(|name| name.starts_with("test"));
            !is_class || source.tests[at + 1..].iter().any(within)
        })
        .collect();
    let mut keep = with_tests.into_iter();
    source.tests.retain(|_| keep.next().unwrap_or(true));
    source
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
