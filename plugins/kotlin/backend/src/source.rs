//! What a Kotlin source declares that can be run: main functions and tests, and the names the
//! JVM knows their classes by.
//!
//! The source is read as text, not compiled: comments and strings are blanked first (lines
//! kept), then declarations are followed by their keywords and the braces of their bodies.

use std::path::Path;

/// Annotations that mark a JUnit test function, by simple name.
const TESTS: [&str; 6] = [
    "Test",
    "ParameterizedTest",
    "RepeatedTest",
    "TestFactory",
    "TestTemplate",
    "Theory",
];

/// Something declared and its lines, counted from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// The class around it, or itself, as the JVM names it without the package:
    /// `CartTest$Empty`.
    pub class: String,
    /// The function's name; none for a class.
    pub function: Option<String>,
    /// The line its name is on.
    pub line: usize,
    pub first: usize,
    pub last: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub package: Option<String>,
    /// Outer ones before those in them.
    pub classes: Vec<Place>,
    pub mains: Vec<Place>,
    pub tests: Vec<Place>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum List {
    Classes,
    Mains,
    Tests,
}

/// What a `{` opened: the class whose members are in it, and what was declared with it.
struct Body {
    class: Option<String>,
    /// Neither a function's nor a lambda's: its functions are the class's or the file's.
    members: bool,
    companion: bool,
    declared: Option<(List, usize)>,
}

/// A declaration whose body has not begun yet.
struct Pending {
    class: Option<String>,
    companion: bool,
    declared: Option<(List, usize)>,
    /// How deep in parentheses it was declared: a `{` deeper is in its parameters.
    depth: usize,
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` without its comments and what its strings hold; every line keeps its number.
fn blank(text: &str) -> Vec<char> {
    let mut code: Vec<char> = text.chars().collect();
    let starts = |code: &[char], at: usize, what: &str| {
        what.chars()
            .enumerate()
            .all(|(i, c)| code.get(at + i) == Some(&c))
    };
    let mut at = 0;
    while at < code.len() {
        let end = if starts(&code, at, "//") {
            code[at..]
                .iter()
                .position(|c| *c == '\n')
                .map_or(code.len(), |n| at + n)
        } else if starts(&code, at, "/*") {
            // They nest.
            let (mut depth, mut to) = (1, at + 2);
            while to < code.len() && depth > 0 {
                if starts(&code, to, "/*") {
                    depth += 1;
                    to += 2;
                } else if starts(&code, to, "*/") {
                    depth -= 1;
                    to += 2;
                } else {
                    to += 1;
                }
            }
            to.min(code.len())
        } else if starts(&code, at, "\"\"\"") {
            let mut to = at + 3;
            while to < code.len() && !starts(&code, to, "\"\"\"") {
                to += 1;
            }
            // Quotes just before the closing ones belong to the text.
            to = (to + 3).min(code.len());
            while code.get(to) == Some(&'"') {
                to += 1;
            }
            to
        } else if matches!(code[at], '"' | '\'') {
            let quote = code[at];
            let mut to = at + 1;
            while to < code.len() && code[to] != quote && code[to] != '\n' {
                to += if code[to] == '\\' { 2 } else { 1 };
            }
            (to + 1).min(code.len())
        } else if code[at] == '`' {
            // A name, kept as it is.
            let to = code[at + 1..].iter().position(|c| matches!(c, '`' | '\n'));
            at = to.map_or(code.len(), |n| at + n + 2);
            continue;
        } else {
            at += 1;
            continue;
        };
        for c in &mut code[at..end] {
            if *c != '\n' {
                *c = ' ';
            }
        }
        at = end;
    }
    code
}

/// The class the functions of the file named `stem` are in.
fn file_class(text: &str, stem: &str) -> String {
    let named = text.split("@file:").skip(1).find_map(|rest| {
        let rest = rest.trim_start_matches("[").trim_start();
        let rest = rest
            .strip_prefix("JvmName")?
            .trim_start()
            .strip_prefix('(')?;
        let rest = rest.trim_start().strip_prefix('"')?;
        rest.split('"').next().map(str::to_string)
    });
    named.unwrap_or_else(|| {
        let mut name: String = stem
            .chars()
            .map(|c| if is_word(c) { c } else { '_' })
            .collect();
        if let Some(first) = name.get(..1) {
            let first = first.to_uppercase();
            name.replace_range(..1, &first);
        }
        format!("{name}Kt")
    })
}

struct Reader {
    code: Vec<char>,
    at: usize,
    line: usize,
}

impl Reader {
    fn peek(&self) -> Option<char> {
        self.code.get(self.at).copied()
    }

    fn step(&mut self) {
        if self.peek() == Some('\n') {
            self.line += 1;
        }
        self.at += 1;
    }

    fn space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.step();
        }
    }

    /// A name, in backticks or not.
    fn name(&mut self) -> String {
        let mut name = String::new();
        if self.peek() == Some('`') {
            self.step();
            while let Some(c) = self.peek().filter(|c| !matches!(c, '`' | '\n')) {
                name.push(c);
                self.step();
            }
            self.step();
        } else {
            while let Some(c) = self.peek().filter(|c| is_word(*c)) {
                name.push(c);
                self.step();
            }
        }
        name
    }

    /// Names with dots between them.
    fn path(&mut self) -> Vec<String> {
        let mut path = vec![self.name()];
        while self.peek() == Some('.') {
            self.step();
            path.push(self.name());
        }
        path
    }

    /// Skips `<…>`.
    fn generics(&mut self) {
        let mut depth = 0;
        while let Some(c) = self.peek() {
            match c {
                '<' => depth += 1,
                '>' => depth -= 1,
                _ => {}
            }
            if depth == 0 && c != '>' {
                return;
            }
            self.step();
        }
    }
}

impl Source {
    /// Reads the source in the file named `stem`.
    pub fn read(stem: &str, text: &str) -> Self {
        let file = file_class(text, stem);
        let mut found = Self::default();
        let mut reader = Reader {
            code: blank(text),
            at: 0,
            line: 0,
        };
        let mut bodies: Vec<Body> = Vec::new();
        let mut pending: Option<Pending> = None;
        let mut depth = 0;
        // The annotations before the next declaration, and the line the first is on.
        let mut marks: Vec<String> = Vec::new();
        let mut marked = None;
        let mut companion = false;
        while let Some(c) = reader.peek() {
            let line = reader.line;
            match c {
                '{' => {
                    reader.step();
                    let outer = bodies.last().and_then(|b| b.class.clone());
                    bodies.push(match pending.take_if(|p| p.depth == depth) {
                        Some(p) => Body {
                            members: p.class.is_some(),
                            class: p.class.or(outer),
                            companion: p.companion,
                            declared: p.declared,
                        },
                        None => Body {
                            class: outer,
                            members: false,
                            companion: false,
                            declared: None,
                        },
                    });
                    marks.clear();
                }
                '}' => {
                    reader.step();
                    if let Some((list, index)) = bodies.pop().and_then(|b| b.declared) {
                        found.list(list)[index].last = line;
                    }
                    pending = None;
                    marks.clear();
                }
                '(' | '[' => {
                    depth += 1;
                    reader.step();
                }
                ')' | ']' => {
                    depth = depth.saturating_sub(1);
                    reader.step();
                }
                '@' => {
                    reader.step();
                    let name = reader.path().pop().unwrap_or_default();
                    // Of the file, or for a part of the declaration: `@file:`, `@field:`.
                    if reader.peek() != Some(':') {
                        if marks.is_empty() {
                            marked = Some(line);
                        }
                        marks.push(name);
                    }
                }
                c if c == '`' || is_word(c) => {
                    // `String::class`, `a.object`: no declaration.
                    let before = reader.at.checked_sub(1).map(|i| reader.code[i]);
                    let quoted = c == '`';
                    let word = reader.name();
                    if quoted || matches!(before, Some(':' | '.')) {
                        continue;
                    }
                    let first = marked.filter(|_| !marks.is_empty()).unwrap_or(line);
                    match word.as_str() {
                        "package" if bodies.is_empty() && found.package.is_none() => {
                            reader.space();
                            found.package = Some(reader.path().join("."));
                        }
                        "companion" => companion = true,
                        "class" | "interface" | "object" => {
                            reader.space();
                            let line = reader.line;
                            let mut name = reader.name();
                            let companion = std::mem::take(&mut companion) && word == "object";
                            if companion && name.is_empty() {
                                name = "Companion".into();
                            }
                            let outer = bodies.last();
                            if outer.is_some_and(|b| !b.members) || name.is_empty() {
                                // In a function, or without a name: nothing of it runs alone.
                                pending = Some(Pending {
                                    class: None,
                                    companion: false,
                                    declared: None,
                                    depth,
                                });
                            } else {
                                let class = match outer.and_then(|b| b.class.as_deref()) {
                                    Some(outer) => format!("{outer}${name}"),
                                    None => name,
                                };
                                found.classes.push(Place {
                                    class: class.clone(),
                                    function: None,
                                    line,
                                    first,
                                    last: line,
                                });
                                let declared = Some((List::Classes, found.classes.len() - 1));
                                pending = Some(Pending {
                                    class: Some(class),
                                    companion,
                                    declared,
                                    depth,
                                });
                            }
                            marks.clear();
                        }
                        "fun" => {
                            reader.space();
                            if reader.peek() == Some('<') {
                                reader.generics();
                                reader.space();
                            }
                            let line = reader.line;
                            let path = reader.path();
                            // `fun interface`, whose name comes next.
                            if path == ["interface"] {
                                reader.at -= "interface".len();
                                continue;
                            }
                            let declared =
                                found.function(&path, &marks, bodies.last(), &file, line, first);
                            pending = Some(Pending {
                                class: None,
                                companion: false,
                                declared,
                                depth,
                            });
                            marks.clear();
                        }
                        "val" | "var" | "init" | "constructor" | "typealias" if depth == 0 => {
                            pending = None;
                            marks.clear();
                        }
                        _ => {}
                    }
                }
                _ => reader.step(),
            }
        }
        found
    }

    fn list(&mut self, list: List) -> &mut Vec<Place> {
        match list {
            List::Classes => &mut self.classes,
            List::Mains => &mut self.mains,
            List::Tests => &mut self.tests,
        }
    }

    /// Keeps the function called `path` when it is a main function or a test.
    fn function(
        &mut self,
        path: &[String],
        marks: &[String],
        body: Option<&Body>,
        file: &str,
        line: usize,
        first: usize,
    ) -> Option<(List, usize)> {
        let [name] = path else {
            return None; // of another type
        };
        let marked = |wanted: &str| marks.iter().any(|mark| mark == wanted);
        let (list, class) = match body {
            None if name == "main" => (List::Mains, file.to_string()),
            Some(body) if body.members => {
                let class = body.class.clone()?;
                if TESTS.iter().any(|test| marked(test)) {
                    (List::Tests, class)
                } else if name == "main" && marked("JvmStatic") {
                    // A companion's static functions are the class's around it.
                    let outer = class.rsplit_once('$').filter(|_| body.companion);
                    (
                        List::Mains,
                        outer.map_or(class.clone(), |(outer, _)| outer.to_string()),
                    )
                } else {
                    return None;
                }
            }
            _ => return None,
        };
        let place = Place {
            class,
            function: Some(name.clone()),
            line,
            first,
            last: line,
        };
        let all = self.list(list);
        all.push(place);
        Some((list, all.len() - 1))
    }

    /// `class` with the package before it.
    pub fn full(&self, class: &str) -> String {
        match &self.package {
            Some(package) => format!("{package}.{class}"),
            None => class.to_string(),
        }
    }

    /// The test function around `line`, else the innermost class around it with tests, else the
    /// first such class.
    pub fn test_at(&self, line: usize) -> Option<&Place> {
        let around = |place: &&Place| (place.first..=place.last).contains(&line);
        if let Some(test) = self.tests.iter().find(around) {
            return Some(test);
        }
        let classes = || self.classes.iter().filter(|class| self.has_tests(class));
        classes().rfind(around).or(classes().next())
    }

    /// Whether `class`, or one in it, has tests.
    pub fn has_tests(&self, class: &Place) -> bool {
        self.tests.iter().any(|test| {
            test.class
                .strip_prefix(&class.class)
                .is_some_and(|rest| rest.is_empty() || rest.starts_with('$'))
        })
    }

    /// Whether the source has `class`, named in full: one it declares or its functions'.
    pub fn declares(&self, class: &str) -> bool {
        let all = self.classes.iter().chain(&self.mains);
        all.into_iter()
            .any(|place| self.full(&place.class) == class)
    }
}

/// Reads the Kotlin source at `path`; none for another file.
pub fn of(path: &Path, text: &str) -> Option<Source> {
    path.extension().filter(|e| *e == "kt")?;
    Some(Source::read(path.file_stem()?.to_str()?, text))
}

#[cfg(test)]
#[path = "source_test.rs"]
mod tests;
