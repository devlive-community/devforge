//! Just enough JSON, YAML and properties for indexes: forgiving readers that make one kind of
//! tree of each ([`Node`], every value and key with its offset), the [`JsonPath`] subset that
//! picks values in it, and the paths of its keys.
//!
//! The YAML reader takes block mappings and sequences (`key: value`, `- item`, a mapping in an
//! item), plain and quoted scalars, block scalars (`|`, `>`), comments and documents (`---`);
//! a flow collection (`[a, b]`, `{a: b}`) is one scalar. Anchors and tags are left out of
//! values. The properties reader takes `key=value`, `key: value` and `key value` lines,
//! comments, escapes and lines continued with `\`; its keys are flat.
//!
//! A JSONPath here starts with `$`, and its steps are `.name`, `['name']`, `.*`, `[*]`, `[n]`
//! and `..name` or `..*` (at any depth). A path ending with `~` picks the names of what it
//! reaches in mappings, not their values. Values are scalars: what reaches a mapping or a list
//! picks nothing.

use devforge_base::{Error, Result};

/// A value, with the offset where it starts.
#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    Scalar(String, usize),
    List(Vec<Node>, usize),
    /// Each key with its offset, and its value.
    Map(Vec<(String, usize, Node)>, usize),
}

impl Node {
    fn at(&self) -> usize {
        match self {
            Self::Scalar(_, at) | Self::List(_, at) | Self::Map(_, at) => *at,
        }
    }
}

// ---------------------------------------------------------------- JSON

/// The value of a JSON document (comments and trailing commas allowed), if it reads.
pub fn read_json(content: &[u8]) -> Option<Node> {
    let text = String::from_utf8_lossy(content);
    let mut reader = Json {
        bytes: text.as_bytes(),
        text: &text,
        at: 0,
        depth: 0,
    };
    reader.value()
}

/// Nesting deeper than this is not read.
const MAX_DEPTH: usize = 256;

struct Json<'a> {
    bytes: &'a [u8],
    text: &'a str,
    at: usize,
    depth: usize,
}

impl Json<'_> {
    fn value(&mut self) -> Option<Node> {
        self.blanks();
        let at = self.at;
        match *self.bytes.get(at)? {
            b'{' => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return None;
                }
                self.at += 1;
                let mut entries = Vec::new();
                loop {
                    self.blanks();
                    match self.bytes.get(self.at)? {
                        b'}' => {
                            self.at += 1;
                            break;
                        }
                        b',' => self.at += 1,
                        b'"' => {
                            let key_at = self.at + 1;
                            let key = self.string()?;
                            self.blanks();
                            if self.bytes.get(self.at) != Some(&b':') {
                                return None;
                            }
                            self.at += 1;
                            let value = self.value()?;
                            entries.push((key, key_at, value));
                        }
                        _ => return None,
                    }
                }
                self.depth -= 1;
                Some(Node::Map(entries, at))
            }
            b'[' => {
                self.depth += 1;
                if self.depth > MAX_DEPTH {
                    return None;
                }
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.blanks();
                    match self.bytes.get(self.at)? {
                        b']' => {
                            self.at += 1;
                            break;
                        }
                        b',' => self.at += 1,
                        _ => items.push(self.value()?),
                    }
                }
                self.depth -= 1;
                Some(Node::List(items, at))
            }
            b'"' => {
                let value = self.string()?;
                Some(Node::Scalar(value, at + 1))
            }
            _ => {
                let end = self.bytes[at..]
                    .iter()
                    .position(|b| b",]}".contains(b) || b.is_ascii_whitespace() || *b == b'/')
                    .map_or(self.bytes.len(), |n| at + n);
                if end == at {
                    return None;
                }
                self.at = end;
                Some(Node::Scalar(self.text[at..end].to_string(), at))
            }
        }
    }

    /// The string at the cursor, its escapes decoded.
    fn string(&mut self) -> Option<String> {
        self.at += 1;
        let mut out = String::new();
        loop {
            let from = self.at;
            let stop = self.bytes[from..]
                .iter()
                .position(|b| *b == b'"' || *b == b'\\')?;
            out.push_str(&self.text[from..from + stop]);
            self.at = from + stop;
            if self.bytes[self.at] == b'"' {
                self.at += 1;
                return Some(out);
            }
            let escaped = *self.bytes.get(self.at + 1)?;
            self.at += 2;
            match escaped {
                b'n' => out.push('\n'),
                b't' => out.push('\t'),
                b'r' => out.push('\r'),
                b'b' => out.push('\u{8}'),
                b'f' => out.push('\u{c}'),
                b'u' => {
                    let hex = self.text.get(self.at..self.at + 4)?;
                    self.at += 4;
                    out.push(
                        u32::from_str_radix(hex, 16)
                            .ok()
                            .and_then(char::from_u32)
                            .unwrap_or('\u{fffd}'),
                    );
                }
                other => out.push(char::from(other)),
            }
        }
    }

    /// Skips white space and comments.
    fn blanks(&mut self) {
        loop {
            while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_whitespace() {
                self.at += 1;
            }
            let rest = &self.bytes[self.at..];
            if rest.starts_with(b"//") {
                self.at = rest
                    .iter()
                    .position(|b| *b == b'\n')
                    .map_or(self.bytes.len(), |n| self.at + n);
            } else if rest.starts_with(b"/*") {
                self.at = rest
                    .windows(2)
                    .skip(2)
                    .position(|w| w == b"*/")
                    .map_or(self.bytes.len(), |n| self.at + n + 4);
            } else {
                return;
            }
        }
    }
}

// ---------------------------------------------------------------- YAML

/// The documents of a YAML file.
pub fn read_yaml(content: &[u8]) -> Vec<Node> {
    let text = String::from_utf8_lossy(content);
    let mut lines = Vec::new();
    let mut at = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        lines.push(Line {
            text: line.to_string(),
            at,
        });
        at += raw.len();
    }
    let mut documents = Vec::new();
    let mut start = 0;
    for (index, line) in lines.iter().enumerate() {
        if line.text.starts_with("---") || line.text.starts_with("...") {
            documents.push(&lines[start..index]);
            start = index + 1;
        }
    }
    documents.push(&lines[start..]);
    documents
        .into_iter()
        .filter_map(|document| {
            let mut reader = Yaml {
                lines: document,
                next: 0,
            };
            reader.skip_blank();
            let indent = reader.indent()?;
            reader.block(indent)
        })
        .collect()
}

#[derive(Debug)]
struct Line {
    text: String,
    at: usize,
}

struct Yaml<'a> {
    lines: &'a [Line],
    next: usize,
}

impl Yaml<'_> {
    /// Skips blank and comment lines.
    fn skip_blank(&mut self) {
        while let Some(line) = self.lines.get(self.next) {
            let trimmed = line.text.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                self.next += 1;
            } else {
                return;
            }
        }
    }

    /// The indentation of the next line, if any.
    fn indent(&self) -> Option<usize> {
        let line = self.lines.get(self.next)?;
        Some(line.text.len() - line.text.trim_start_matches(' ').len())
    }

    /// The block (mapping, sequence or scalar) whose lines are indented by `indent`.
    fn block(&mut self, indent: usize) -> Option<Node> {
        self.skip_blank();
        let line = self.lines.get(self.next)?;
        let content = &line.text[indent.min(line.text.len())..];
        if content == "-" || content.starts_with("- ") {
            Some(self.sequence(indent))
        } else if split_key(content).is_some() {
            Some(self.mapping(indent, None))
        } else {
            self.next += 1;
            let (value, offset) = scalar(content, line.at + indent);
            Some(Node::Scalar(value, offset))
        }
    }

    fn sequence(&mut self, indent: usize) -> Node {
        let start = self.lines[self.next].at + indent;
        let mut items = Vec::new();
        loop {
            self.skip_blank();
            let Some(line) = self.lines.get(self.next) else {
                break;
            };
            if self.indent() != Some(indent) {
                break;
            }
            let content = &line.text[indent..];
            if !(content == "-" || content.starts_with("- ")) {
                break;
            }
            let rest = content[1..].trim_start();
            let rest_indent = indent + content.len() - rest.len();
            let at = line.at + rest_indent;
            if rest.is_empty() || rest.starts_with('#') {
                self.next += 1;
                self.skip_blank();
                match self.indent() {
                    Some(deeper) if deeper > indent => {
                        if let Some(node) = self.block(deeper) {
                            items.push(node);
                        }
                    }
                    _ => items.push(Node::Scalar(String::new(), at)),
                }
            } else if split_key(rest).is_some() {
                // A mapping in the item: its first key on the item's line.
                items.push(self.mapping(rest_indent, Some(rest_indent)));
            } else {
                self.next += 1;
                let (value, offset) = self.value(rest, at, indent);
                items.push(Node::Scalar(value, offset));
            }
        }
        Node::List(items, start)
    }

    /// The mapping whose keys are indented by `indent`; with `first`, its first key stands
    /// after an item's `- ` on the current line.
    fn mapping(&mut self, indent: usize, first: Option<usize>) -> Node {
        let start = self.lines[self.next].at + indent;
        let mut entries = Vec::new();
        let mut on_item_line = first.is_some();
        loop {
            if !on_item_line {
                self.skip_blank();
                if self.indent() != Some(indent) {
                    break;
                }
            }
            on_item_line = false;
            let Some(line) = self.lines.get(self.next) else {
                break;
            };
            let content = &line.text[indent..];
            let Some((key, rest)) = split_key(content) else {
                break;
            };
            let key_at = line.at + indent + usize::from(key.1);
            let rest_trimmed = rest.trim_start();
            let rest_at = line.at + line.text.len() - rest_trimmed.len();
            self.next += 1;
            let value = if rest_trimmed.is_empty() || rest_trimmed.starts_with('#') {
                self.skip_blank();
                match self.indent() {
                    Some(deeper) if deeper > indent => self.block(deeper),
                    // A sequence may stand at the key's indentation.
                    Some(same) if same == indent && self.starts_item(indent) => {
                        Some(self.sequence(indent))
                    }
                    _ => None,
                }
                .unwrap_or(Node::Scalar(String::new(), rest_at))
            } else {
                let (value, offset) = self.value(rest_trimmed, rest_at, indent);
                Node::Scalar(value, offset)
            };
            entries.push((key.0, key_at, value));
        }
        Node::Map(entries, start)
    }

    fn starts_item(&self, indent: usize) -> bool {
        self.lines.get(self.next).is_some_and(|line| {
            let content = &line.text[indent.min(line.text.len())..];
            content == "-" || content.starts_with("- ")
        })
    }

    /// The scalar `text` at `at` on a line of `indent`; a block scalar takes the lines
    /// indented more.
    fn value(&mut self, text: &str, at: usize, indent: usize) -> (String, usize) {
        let marker = strip_properties(text);
        if marker.starts_with('|') || marker.starts_with('>') {
            let mut lines = Vec::new();
            let mut first = None;
            while let Some(line) = self.lines.get(self.next) {
                let deeper = line.text.len() - line.text.trim_start_matches(' ').len();
                if !line.text.trim().is_empty() && deeper <= indent {
                    break;
                }
                if first.is_none() && !line.text.trim().is_empty() {
                    first = Some(line.at + deeper);
                }
                lines.push(line.text.trim().to_string());
                self.next += 1;
            }
            let joiner = if marker.starts_with('|') { "\n" } else { " " };
            return (lines.join(joiner).trim().to_string(), first.unwrap_or(at));
        }
        scalar(text, at)
    }
}

/// The key of a mapping line (unquoted, with its offset in the line) and what follows `:`.
fn split_key(content: &str) -> Option<((String, u8), &str)> {
    let bytes = content.as_bytes();
    match bytes.first()? {
        quote @ (b'"' | b'\'') => {
            let end = content[1..].find(char::from(*quote))? + 1;
            let rest = content[end + 1..].trim_start();
            let rest = rest.strip_prefix(':')?;
            if !(rest.is_empty() || rest.starts_with(' ')) {
                return None;
            }
            Some(((content[1..end].to_string(), 1), rest))
        }
        b'#' | b'-' | b'[' | b'{' | b'|' | b'>' | b'&' | b'*' | b'!' | b'%' | b'@' | b'`' => None,
        _ => {
            let mut search = 0;
            loop {
                let colon = content[search..].find(':')? + search;
                let after = &content[colon + 1..];
                if after.is_empty() || after.starts_with(' ') || after.starts_with('\t') {
                    let key = content[..colon].trim_end();
                    if key.contains(" #") {
                        return None;
                    }
                    return Some(((key.to_string(), 0), after));
                }
                search = colon + 1;
            }
        }
    }
}

/// `text` without an anchor or a tag before it.
fn strip_properties(text: &str) -> &str {
    let mut rest = text;
    while rest.starts_with('&') || rest.starts_with('!') {
        rest = rest.find(' ').map_or("", |n| rest[n..].trim_start());
    }
    rest
}

/// The value of a scalar written as `text` at `at`: unquoted, its comment left out.
fn scalar(text: &str, at: usize) -> (String, usize) {
    let stripped = strip_properties(text);
    let at = at + text.len() - stripped.len();
    match stripped.as_bytes().first() {
        Some(b'"') => {
            let mut reader = Json {
                bytes: stripped.as_bytes(),
                text: stripped,
                at: 0,
                depth: 0,
            };
            let value = reader.string().unwrap_or_else(|| stripped[1..].to_string());
            (value, at + 1)
        }
        Some(b'\'') => {
            let body = &stripped[1..];
            let mut out = String::new();
            let mut chars = body.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\'' {
                    if chars.peek() == Some(&'\'') {
                        chars.next();
                        out.push('\'');
                        continue;
                    }
                    break;
                }
                out.push(c);
            }
            (out, at + 1)
        }
        _ => {
            let end = stripped.find(" #").unwrap_or(stripped.len());
            (stripped[..end].trim_end().to_string(), at)
        }
    }
}

// ---------------------------------------------------------------- properties

/// The entries of a properties file, as a mapping of its keys.
pub fn read_properties(content: &[u8]) -> Node {
    let text = String::from_utf8_lossy(content);
    let mut entries = Vec::new();
    let mut lines = text.split_inclusive('\n');
    let mut at = 0;
    while let Some(raw) = lines.next() {
        let line_at = at;
        at += raw.len();
        let line = raw.trim_end_matches(['\n', '\r']);
        let trimmed = line.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('!') {
            continue;
        }
        let mut logical = trimmed.to_string();
        while ends_continued(&logical) {
            logical.pop();
            let Some(next) = lines.next() else {
                break;
            };
            at += next.len();
            logical.push_str(next.trim_end_matches(['\n', '\r']).trim_start());
        }
        let key_at = line_at + line.len() - trimmed.len();
        let (key, value, value_offset) = split_property(&logical);
        if key.is_empty() {
            continue;
        }
        entries.push((key, key_at, Node::Scalar(value, key_at + value_offset)));
    }
    Node::Map(entries, 0)
}

/// Whether `line` ends with an odd number of backslashes.
fn ends_continued(line: &str) -> bool {
    line.bytes().rev().take_while(|b| *b == b'\\').count() % 2 == 1
}

/// The key, the value and where the value starts in `line`.
fn split_property(line: &str) -> (String, String, usize) {
    let mut key = String::new();
    let mut chars = line.char_indices().peekable();
    let mut value_from = line.len();
    while let Some((at, c)) = chars.next() {
        match c {
            '\\' => {
                if let Some((_, escaped)) = chars.next() {
                    key.push(unescape(escaped));
                }
            }
            '=' | ':' => {
                value_from = at + 1;
                break;
            }
            c if c.is_whitespace() => {
                value_from = at;
                break;
            }
            c => key.push(c),
        }
    }
    let rest = &line[value_from..];
    let rest = rest.trim_start();
    let rest = rest.strip_prefix(['=', ':']).map_or(rest, str::trim_start);
    let offset = line.len() - rest.len();
    let mut value = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(escaped) = chars.next() {
                value.push(unescape(escaped));
            }
        } else {
            value.push(c);
        }
    }
    (key, value, offset)
}

fn unescape(c: char) -> char {
    match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        other => other,
    }
}

// ---------------------------------------------------------------- JSONPath

#[derive(Debug, Clone, PartialEq, Eq)]
enum Step {
    /// A member by name, or every member and item.
    Child(Option<String>),
    /// An item by position.
    Index(usize),
    /// A member by name at any depth, or everything below.
    Descendant(Option<String>),
}

/// A compiled JSONPath of the subset this module reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonPath {
    steps: Vec<Step>,
    /// Picks the names of what it reaches.
    names: bool,
}

impl JsonPath {
    pub fn parse(source: &str) -> Result<Self> {
        let invalid = |reason: &str| {
            Error::new("index.jsonpath-invalid")
                .with("jsonpath", source)
                .with("reason", reason)
        };
        let (body, names) = match source.strip_suffix('~') {
            Some(body) => (body, true),
            None => (source, false),
        };
        let mut rest = body
            .strip_prefix('$')
            .ok_or_else(|| invalid("a path starts with $"))?;
        let mut steps = Vec::new();
        while !rest.is_empty() {
            if let Some(after) = rest.strip_prefix("..") {
                let (name, next) = member_name(after);
                if name.is_empty() {
                    return Err(invalid("a step has no name"));
                }
                steps.push(Step::Descendant((name != "*").then(|| name.to_string())));
                rest = next;
            } else if let Some(after) = rest.strip_prefix('.') {
                let (name, next) = member_name(after);
                if name.is_empty() {
                    return Err(invalid("a step has no name"));
                }
                steps.push(Step::Child((name != "*").then(|| name.to_string())));
                rest = next;
            } else if let Some(after) = rest.strip_prefix('[') {
                let end = after
                    .find(']')
                    .ok_or_else(|| invalid("a bracket is not closed"))?;
                let inside = after[..end].trim();
                steps.push(if inside == "*" {
                    Step::Child(None)
                } else if let Some(quoted) = inside
                    .strip_prefix('\'')
                    .and_then(|s| s.strip_suffix('\''))
                    .or_else(|| inside.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                {
                    Step::Child(Some(quoted.to_string()))
                } else {
                    Step::Index(inside.parse().map_err(|_| invalid("not a position"))?)
                });
                rest = &after[end + 1..];
            } else {
                return Err(invalid("unexpected text"));
            }
        }
        Ok(Self { steps, names })
    }

    /// The values (or names) the path picks in `root`, each with its offset.
    pub fn select(&self, root: &Node) -> Vec<(String, usize)> {
        // What the path reached: each node with its name and the name's offset, if it is a
        // member of a mapping.
        let mut reached: Vec<(&Node, Option<(&str, usize)>)> = vec![(root, None)];
        for step in &self.steps {
            let mut next = Vec::new();
            for (node, _) in reached {
                match step {
                    Step::Child(name) => children(node, name.as_deref(), &mut next),
                    Step::Index(index) => {
                        if let Node::List(items, _) = node
                            && let Some(item) = items.get(*index)
                        {
                            next.push((item, None));
                        }
                    }
                    Step::Descendant(name) => descendants(node, name.as_deref(), &mut next),
                }
            }
            reached = next;
        }
        reached
            .into_iter()
            .filter_map(|(node, name)| {
                if self.names {
                    name.map(|(name, at)| (name.to_string(), at))
                } else if let Node::Scalar(value, at) = node {
                    (!value.is_empty()).then(|| (value.clone(), *at))
                } else {
                    None
                }
            })
            .collect()
    }
}

type Reached<'a> = Vec<(&'a Node, Option<(&'a str, usize)>)>;

fn children<'a>(node: &'a Node, name: Option<&str>, out: &mut Reached<'a>) {
    match node {
        Node::Map(entries, _) => {
            for (key, at, value) in entries {
                if name.is_none_or(|n| n == key) {
                    out.push((value, Some((key, *at))));
                }
            }
        }
        Node::List(items, _) if name.is_none() => out.extend(items.iter().map(|i| (i, None))),
        _ => {}
    }
}

fn descendants<'a>(node: &'a Node, name: Option<&str>, out: &mut Reached<'a>) {
    let mut found = Vec::new();
    children(node, None, &mut found);
    for (child, member) in found {
        if name.is_none() || member.is_some_and(|(key, _)| Some(key) == name) {
            out.push((child, member));
        }
        descendants(child, name, out);
    }
}

/// The name a step of a dotted path starts with, and what follows it.
fn member_name(text: &str) -> (&str, &str) {
    let end = text.find(['.', '[']).unwrap_or(text.len());
    (&text[..end], &text[end..])
}

// ---------------------------------------------------------------- key paths

/// The path of every leaf of `root` (a scalar, or an empty mapping or list) that is in a
/// mapping or a list: its keys joined by `.`, positions in lists as `[n]`; each with the offset
/// of its last key.
pub fn key_paths(root: &Node) -> Vec<(String, usize)> {
    let mut out = Vec::new();
    walk(root, &mut String::new(), None, &mut out);
    out
}

fn walk(node: &Node, path: &mut String, at: Option<usize>, out: &mut Vec<(String, usize)>) {
    let empty = match node {
        Node::Map(entries, _) => {
            for (key, key_at, value) in entries {
                let length = path.len();
                if !path.is_empty() {
                    path.push('.');
                }
                path.push_str(key);
                walk(value, path, Some(*key_at), out);
                path.truncate(length);
            }
            entries.is_empty()
        }
        Node::List(items, _) => {
            for (index, item) in items.iter().enumerate() {
                let length = path.len();
                path.push_str(&format!("[{index}]"));
                walk(item, path, Some(at.unwrap_or_else(|| item.at())), out);
                path.truncate(length);
            }
            items.is_empty()
        }
        Node::Scalar(..) => true,
    };
    if empty && !path.is_empty() {
        out.push((path.clone(), at.unwrap_or_else(|| node.at())));
    }
}
