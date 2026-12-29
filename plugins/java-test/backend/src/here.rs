//! The JUnit configuration of a source being edited (`produce` of the implementation
//! `tests`): on a line of a test method, that method; elsewhere in a class with tests, the
//! innermost class around it with tests; nothing in a source without tests. `places` lists the
//! lines of those classes and methods.
//!
//! The source is read as text, not parsed: comments, strings and character literals are
//! blanked first (lines kept), then each test annotation is followed to the method it marks
//! and the braces of that method's body are counted.

use std::path::Path;

use devforge_process_sdk::test_folder::TestFolder;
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

/// The annotation that marks a JMH benchmark.
const BENCHMARK_ANNOTATIONS: [&str; 1] = ["Benchmark"];

/// A test method: its name and its lines, counted from 0, the annotation's first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestMethod {
    pub name: String,
    /// The line its name is on.
    pub line: usize,
    pub first: usize,
    pub last: usize,
}

/// A class (or interface, enum, record) and its lines, counted from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Class {
    /// With the classes around it, as the JVM names it: `CartTest$Empty`.
    name: String,
    first: usize,
    last: usize,
}

/// The classes with tests in a source and its test methods.
struct Source {
    package: Option<String>,
    /// Outer ones before those in them.
    classes: Vec<Class>,
    methods: Vec<TestMethod>,
}

impl Source {
    /// `None` for a file that is no Java source with methods marked by `annotations`.
    fn read(path: &Path, text: &str, annotations: &[&str]) -> Option<Self> {
        if path.extension().is_none_or(|e| e != "java") {
            return None;
        }
        let code = blank(text);
        let methods = marked_methods(&code, annotations);
        if methods.is_empty() {
            return None;
        }
        let mut classes = classes_of(&code);
        classes.retain(|class| {
            methods
                .iter()
                .any(|m| (class.first..=class.last).contains(&m.line))
        });
        Some(Self {
            package: package_of(&code),
            classes,
            methods,
        })
    }

    /// The innermost class around `line`, else the first.
    fn class_at(&self, line: usize) -> Option<&Class> {
        self.classes
            .iter()
            .rfind(|class| (class.first..=class.last).contains(&line))
            .or(self.classes.first())
    }

    fn method_at(&self, line: usize) -> Option<&TestMethod> {
        self.methods
            .iter()
            .find(|m| (m.first..=m.last).contains(&line))
    }

    /// The innermost class around `line`, else the first, as the JVM names it in full.
    fn full_class_at(&self, line: usize) -> Option<String> {
        let simple = &self.class_at(line)?.name;
        Some(match &self.package {
            Some(package) => format!("{package}.{simple}"),
            None => simple.clone(),
        })
    }

    /// Where line `line` is, as the runner tells it of the tests there.
    fn location_at(&self, line: usize) -> Option<Value> {
        let class = self.full_class_at(line)?;
        Some(match self.method_at(line) {
            Some(method) => json!({ "class": class, "method": method.name }),
            None => json!({ "class": class }),
        })
    }

    fn name_at(&self, line: usize) -> Option<String> {
        let class = self.class_at(line)?.name.replace('$', ".");
        Some(match self.method_at(line) {
            Some(method) => format!("{class}.{}", method.name),
            None => class,
        })
    }
}

/// The configuration for line `line` (counted from 0) of the source at `path`, its text `text`.
pub fn produce(path: &Path, text: &str, line: usize) -> Option<Value> {
    configuration(&Source::read(path, text, &TEST_ANNOTATIONS)?, line)
}

/// The first class with tests of each source in `folder`, named in full, and its package.
pub fn classes_in(folder: &TestFolder) -> Vec<(String, String)> {
    folder
        .found(|path, text| {
            let source = Source::read(path, text, &TEST_ANNOTATIONS)?;
            let class = source.full_class_at(0)?;
            Some((class, source.package.unwrap_or_default()))
        })
        .collect()
}

/// The benchmark configuration for line `line` of the source at `path`, as [`produce`] makes
/// one of tests.
pub fn produce_benchmark(path: &Path, text: &str, line: usize) -> Option<Value> {
    let source = Source::read(path, text, &BENCHMARK_ANNOTATIONS)?;
    let mut made = configuration(&source, line)?;
    if let Some(options) = made["options"].as_object_mut() {
        options.remove("scope");
    }
    Some(made)
}

fn configuration(source: &Source, line: usize) -> Option<Value> {
    let class = source.full_class_at(line)?;
    let options = match source.method_at(line) {
        Some(method) => {
            json!({ "scope": "method", "className": class, "methodName": method.name })
        }
        None => json!({ "scope": "class", "className": class }),
    };
    Some(json!({ "name": source.name_at(line)?, "options": options }))
}

/// The lines of the source at `path` that run tests, with what [`produce`] calls them and where
/// the runner says they are.
pub fn places(path: &Path, text: &str) -> Vec<Value> {
    let source = Source::read(path, text, &TEST_ANNOTATIONS);
    source.map(|source| lines_of(&source)).unwrap_or_default()
}

/// The lines that run benchmarks.
pub fn benchmark_places(path: &Path, text: &str) -> Vec<Value> {
    let Some(source) = Source::read(path, text, &BENCHMARK_ANNOTATIONS) else {
        return Vec::new();
    };
    let mut places = lines_of(&source);
    for place in &mut places {
        // Only tests have results there.
        if let Some(place) = place.as_object_mut() {
            place.remove("location");
        }
    }
    places
}

fn lines_of(source: &Source) -> Vec<Value> {
    let mut lines: Vec<usize> = source.classes.iter().map(|class| class.first).collect();
    lines.extend(source.methods.iter().map(|method| method.line));
    lines.sort_unstable();
    lines.dedup();
    lines
        .into_iter()
        .filter_map(|line| {
            Some(json!({
                "line": line,
                "name": source.name_at(line)?,
                "location": source.location_at(line)?,
            }))
        })
        .collect()
}

/// The classes `code` (blanked) declares, in the order they start.
fn classes_of(code: &str) -> Vec<Class> {
    let line_of = |at: usize| code[..at].matches('\n').count();
    let mut found: Vec<(Class, usize)> = Vec::new();
    let mut at = 0;
    while let Some(start) = code[at..].find(is_word).map(|offset| at + offset) {
        let end = code[start..]
            .find(|c: char| !is_word(c))
            .map_or(code.len(), |offset| start + offset);
        at = end;
        // `Cart.class` is no declaration.
        if !matches!(&code[start..end], "class" | "interface" | "enum" | "record")
            || code[..start].ends_with('.')
        {
            continue;
        }
        let rest = code[end..].trim_start();
        let name: String = rest.chars().take_while(|c| is_word(*c)).collect();
        if name.is_empty() {
            continue;
        }
        let Some(open) = code[end..].find(['{', ';', '=']).map(|offset| end + offset) else {
            continue;
        };
        if code.as_bytes()[open] != b'{' {
            continue;
        }
        let Some(close) = closing_brace(code, open) else {
            continue;
        };
        let name = match found.iter().rfind(|(_, outer)| *outer > close) {
            Some((outer, _)) => format!("{}${name}", outer.name),
            None => name,
        };
        found.push((
            Class {
                name,
                first: line_of(start),
                last: line_of(close),
            },
            close,
        ));
    }
    found.into_iter().map(|(class, _)| class).collect()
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
    marked_methods(code, &TEST_ANNOTATIONS)
}

/// The methods of `code` (blanked) with one of `annotations`, in order.
fn marked_methods(code: &str, annotations: &[&str]) -> Vec<TestMethod> {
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
        if !annotations.contains(&simple) {
            continue;
        }
        let Some((name, name_at, body)) = method_after(code, name_end) else {
            continue;
        };
        let Some(end) = closing_brace(code, body) else {
            continue;
        };
        found.push(TestMethod {
            name,
            line: line_of(name_at),
            first: line_of(at),
            last: line_of(end),
        });
        from = end;
    }
    found
}

/// The name of the method declared after `at`, where it is and where its body's `{` is: the first word
/// followed by `(`, past other annotations and modifiers, then the `{` after its `)`.
fn method_after(code: &str, at: usize) -> Option<(String, usize, usize)> {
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
                return (bytes[body] == b'{').then(|| (name.to_string(), name_start, body));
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
