//! Just enough XML for indexes: a forgiving reader that makes a tree of elements (their names,
//! attributes and text, with offsets) of any file, well-formed or not, and the paths of the
//! [`XPath`] subset that pick values in it.
//!
//! An XPath here is one or more paths joined by `|`. A path starts with `/` (from the root) or
//! `//` (anywhere), and its steps, joined by `/` or `//`, are an element name, `*`, a group of
//! paths in parentheses joined by `|` (`/project/(groupId|parent/groupId)`), and last
//! `@name` (the value of an attribute) or `text()` (the text, which a path ending at an element
//! picks too). Names are compared without their namespace prefix.

use devforge_base::{Error, Result};

/// An element.
#[derive(Debug, Clone, Default)]
struct Element {
    /// The name without its namespace prefix.
    name: String,
    children: Vec<usize>,
    /// Each attribute's name (without prefix), value and the offset of the value.
    attributes: Vec<(String, String, usize)>,
    text: String,
    /// The offset of the first text that is not blank.
    text_at: Option<usize>,
}

/// The elements of a document; the first is a root holding the top elements.
#[derive(Debug, Clone)]
pub struct Document {
    elements: Vec<Element>,
}

impl Document {
    /// The elements of `content`, read leniently: a tag left open is closed by the end of its
    /// parent, and an end tag of no open element is left out.
    pub fn read(content: &[u8]) -> Self {
        let text = String::from_utf8_lossy(content);
        let bytes = text.as_bytes();
        let mut elements = vec![Element::default()];
        let mut open: Vec<usize> = vec![0];
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] != b'<' {
                let end = find(bytes, at, b"<").unwrap_or(bytes.len());
                let current = *open.last().unwrap_or(&0);
                add_text(&mut elements[current], &text[at..end], at, true);
                at = end;
                continue;
            }
            let rest = &bytes[at..];
            if rest.starts_with(b"<!--") {
                at = find(bytes, at + 4, b"-->").map_or(bytes.len(), |end| end + 3);
            } else if rest.starts_with(b"<![CDATA[") {
                let from = at + 9;
                let end = find(bytes, from, b"]]>").unwrap_or(bytes.len());
                let current = *open.last().unwrap_or(&0);
                add_text(&mut elements[current], &text[from..end], from, false);
                at = (end + 3).min(bytes.len());
            } else if rest.starts_with(b"<?") {
                at = find(bytes, at + 2, b"?>").map_or(bytes.len(), |end| end + 2);
            } else if rest.starts_with(b"<!") {
                at = find(bytes, at + 2, b">").map_or(bytes.len(), |end| end + 1);
            } else if rest.starts_with(b"</") {
                let end = find(bytes, at, b">").unwrap_or(bytes.len());
                let name = local(text[at + 2..end].trim());
                if let Some(depth) = open
                    .iter()
                    .rposition(|e| *e != 0 && elements[*e].name == name)
                {
                    open.truncate(depth);
                }
                at = (end + 1).min(bytes.len());
            } else {
                let (element, end, closed) = read_tag(&text, at);
                let Some(element) = element else {
                    // A lone `<`: text.
                    let current = *open.last().unwrap_or(&0);
                    add_text(&mut elements[current], "<", at, true);
                    at += 1;
                    continue;
                };
                let id = elements.len();
                elements.push(element);
                let parent = *open.last().unwrap_or(&0);
                elements[parent].children.push(id);
                if !closed {
                    open.push(id);
                }
                at = end;
            }
        }
        Self { elements }
    }
}

/// Adds `raw` (at offset `at`) to the text of `element`, references decoded when `decode`.
fn add_text(element: &mut Element, raw: &str, at: usize, decode: bool) {
    if element.text_at.is_none()
        && let Some(skip) = raw.find(|c: char| !c.is_whitespace())
    {
        element.text_at = Some(at + skip);
    }
    if decode {
        element.text.push_str(&decode_references(raw));
    } else {
        element.text.push_str(raw);
    }
}

/// The element of the start tag at `at`, where the tag ends, and whether it closes itself.
fn read_tag(text: &str, at: usize) -> (Option<Element>, usize, bool) {
    let bytes = text.as_bytes();
    let mut pos = at + 1;
    let name_end = scan_name(bytes, pos);
    if name_end == pos {
        return (None, at + 1, true);
    }
    let mut element = Element {
        name: local(&text[pos..name_end]).to_string(),
        ..Element::default()
    };
    pos = name_end;
    loop {
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= bytes.len() {
            return (Some(element), pos, true);
        }
        match bytes[pos] {
            b'>' => return (Some(element), pos + 1, false),
            b'/' if bytes.get(pos + 1) == Some(&b'>') => return (Some(element), pos + 2, true),
            b'<' => return (Some(element), pos, false),
            _ => {}
        }
        let attr_end = scan_name(bytes, pos);
        if attr_end == pos {
            pos += 1;
            continue;
        }
        let name = local(&text[pos..attr_end]).to_string();
        pos = attr_end;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b'=') {
            element.attributes.push((name, String::new(), pos));
            continue;
        }
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        match bytes.get(pos) {
            Some(quote @ (b'"' | b'\'')) => {
                let from = pos + 1;
                let end = find(bytes, from, &[*quote]).unwrap_or(bytes.len());
                element
                    .attributes
                    .push((name, decode_references(&text[from..end]), from));
                pos = (end + 1).min(bytes.len());
            }
            _ => {
                let from = pos;
                while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() && bytes[pos] != b'>' {
                    pos += 1;
                }
                element
                    .attributes
                    .push((name, decode_references(&text[from..pos]), from));
            }
        }
    }
}

fn scan_name(bytes: &[u8], from: usize) -> usize {
    let mut at = from;
    while at < bytes.len()
        && (bytes[at].is_ascii_alphanumeric() || b"_-.:".contains(&bytes[at]) || bytes[at] >= 0x80)
    {
        at += 1;
    }
    at
}

/// `name` without its namespace prefix.
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

/// `text` with its character and entity references (the five of XML) replaced.
fn decode_references(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let Some(end) = rest.bytes().take(12).position(|b| b == b';') else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let decoded = match name {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| name.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    if from >= bytes.len() {
        return None;
    }
    bytes[from..]
        .windows(needle.len())
        .position(|w| w == needle)
        .map(|at| at + from)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Axis {
    Child,
    Descendant,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    Name(String),
    Any,
    Group(Vec<Path>),
    Attribute(String),
    Text,
}

type Path = Vec<(Axis, Step)>;

/// A compiled XPath of the subset this module reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XPath {
    paths: Vec<Path>,
}

impl XPath {
    pub fn parse(source: &str) -> Result<Self> {
        let invalid = |reason: &str| {
            Error::new("index.xpath-invalid")
                .with("xpath", source)
                .with("reason", reason)
        };
        let mut parser = Parser {
            text: source.as_bytes(),
            at: 0,
        };
        let paths = parser.paths(true).map_err(invalid)?;
        if parser.at != parser.text.len() {
            return Err(invalid("unexpected text"));
        }
        Ok(Self { paths })
    }

    /// The values the paths pick in `document`, each with its offset.
    pub fn select(&self, document: &Document) -> Vec<(String, usize)> {
        let mut out = Vec::new();
        for path in &self.paths {
            select_path(document, &[0], path, &mut out);
        }
        out
    }
}

/// Picks with `path` from `from` into `out`.
fn select_path(
    document: &Document,
    from: &[usize],
    path: &[(Axis, Step)],
    out: &mut Vec<(String, usize)>,
) {
    let Some(((axis, step), rest)) = path.split_first() else {
        for id in from {
            let element = &document.elements[*id];
            if *id != 0 {
                let text = element.text.trim();
                if !text.is_empty() {
                    out.push((text.to_string(), element.text_at.unwrap_or(0)));
                }
            }
        }
        return;
    };
    let candidates = |id: usize| -> Vec<usize> {
        match axis {
            Axis::Child => document.elements[id].children.clone(),
            Axis::Descendant => {
                let mut found = Vec::new();
                let mut pending = document.elements[id].children.clone();
                while let Some(next) = pending.pop() {
                    found.push(next);
                    pending.extend(document.elements[next].children.iter().rev());
                }
                found
            }
        }
    };
    match step {
        Step::Attribute(name) => {
            for id in from {
                let elements: Vec<usize> = match axis {
                    Axis::Child => vec![*id],
                    Axis::Descendant => std::iter::once(*id).chain(candidates(*id)).collect(),
                };
                for element in elements {
                    for (attribute, value, at) in &document.elements[element].attributes {
                        if (name == "*" || attribute == name) && !value.trim().is_empty() {
                            out.push((value.trim().to_string(), *at));
                        }
                    }
                }
            }
        }
        Step::Text => select_path(document, from, &[], out),
        Step::Group(paths) => {
            for path in paths {
                let mut joined: Path = path.clone();
                if let Some(first) = joined.first_mut()
                    && *axis == Axis::Descendant
                {
                    first.0 = Axis::Descendant;
                }
                joined.extend(rest.iter().cloned());
                select_path(document, from, &joined, out);
            }
        }
        Step::Name(_) | Step::Any => {
            let mut next = Vec::new();
            for id in from {
                for candidate in candidates(*id) {
                    let matches = match step {
                        Step::Name(name) => document.elements[candidate].name == *name,
                        _ => true,
                    };
                    if matches && !next.contains(&candidate) {
                        next.push(candidate);
                    }
                }
            }
            if !next.is_empty() {
                select_path(document, &next, rest, out);
            }
        }
    }
}

struct Parser<'a> {
    text: &'a [u8],
    at: usize,
}

impl Parser<'_> {
    /// Paths joined by `|`; at the top they start with `/` or `//`.
    fn paths(&mut self, absolute: bool) -> std::result::Result<Vec<Path>, &'static str> {
        let mut paths = vec![self.path(absolute)?];
        loop {
            self.blanks();
            if self.eat(b"|") {
                paths.push(self.path(absolute)?);
            } else {
                return Ok(paths);
            }
        }
    }

    fn path(&mut self, absolute: bool) -> std::result::Result<Path, &'static str> {
        self.blanks();
        let mut path = Vec::new();
        let mut axis = if self.eat(b"//") {
            Axis::Descendant
        } else if self.eat(b"/") {
            Axis::Child
        } else if absolute {
            return Err("a path starts with / or //");
        } else {
            Axis::Child
        };
        loop {
            let step = self.step()?;
            let last = matches!(step, Step::Attribute(_) | Step::Text);
            path.push((axis, step));
            if self.eat(b"//") {
                axis = Axis::Descendant;
            } else if self.eat(b"/") {
                axis = Axis::Child;
            } else {
                return Ok(path);
            }
            if last {
                return Err("nothing follows an attribute or text()");
            }
        }
    }

    fn step(&mut self) -> std::result::Result<Step, &'static str> {
        if self.eat(b"(") {
            let paths = self.paths(false)?;
            self.blanks();
            if !self.eat(b")") {
                return Err("a group is not closed");
            }
            return Ok(Step::Group(paths));
        }
        if self.eat(b"text()") {
            return Ok(Step::Text);
        }
        if self.eat(b"*") {
            return Ok(Step::Any);
        }
        let attribute = self.eat(b"@");
        if attribute && self.eat(b"*") {
            return Ok(Step::Attribute("*".into()));
        }
        let from = self.at;
        self.at = scan_name(self.text, self.at);
        if self.at == from {
            return Err("a step has no name");
        }
        let name = local(std::str::from_utf8(&self.text[from..self.at]).unwrap_or("")).to_string();
        Ok(if attribute {
            Step::Attribute(name)
        } else {
            Step::Name(name)
        })
    }

    fn eat(&mut self, token: &[u8]) -> bool {
        if self.text[self.at..].starts_with(token) {
            self.at += token.len();
            true
        } else {
            false
        }
    }

    fn blanks(&mut self) {
        while self.at < self.text.len() && self.text[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }
}
