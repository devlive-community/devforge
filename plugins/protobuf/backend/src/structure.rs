//! What the editor shows of a file: colors, folds, the outline, selection ranges and problems.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::{Map, Value, json};

use crate::parse::{File, Item, Kind, SCALARS, Span, TokenKind, Use, UseKind};
use crate::project::{Names, World};

/// The largest number a field may have.
const MAX_FIELD: i64 = 536_870_911;
/// The numbers the language keeps for itself.
const KEPT: (i64, i64) = (19_000, 19_999);

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OutlineNode {
    pub name: String,
    pub detail: Option<String>,
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
    pub children: Vec<OutlineNode>,
}

/// Tokens of one style, as `[start, end, start, end, …]`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Highlight {
    pub style: &'static str,
    pub spans: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Diagnostic {
    pub start: usize,
    pub end: usize,
    pub severity: &'static str,
    pub key: &'static str,
    pub params: Map<String, Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Structure {
    pub folds: Vec<Span>,
    pub outline: Vec<OutlineNode>,
    pub ranges: Vec<Span>,
    pub diagnostics: Vec<Diagnostic>,
    pub highlights: Vec<Highlight>,
}

/// The words that are keywords wherever no name is expected.
const KEYWORDS: &[&str] = &[
    "syntax",
    "edition",
    "import",
    "public",
    "weak",
    "package",
    "option",
    "message",
    "enum",
    "service",
    "rpc",
    "returns",
    "stream",
    "oneof",
    "map",
    "extend",
    "extensions",
    "reserved",
    "to",
    "max",
    "optional",
    "required",
    "repeated",
    "group",
];

fn highlights(text: &str, file: &File) -> Vec<Highlight> {
    // What names are; anything else is told by its word.
    let mut known: HashMap<usize, &'static str> = HashMap::new();
    for item in &file.items {
        let style = match item.kind {
            Kind::Message | Kind::Enum | Kind::Service | Kind::Extend => "type",
            Kind::Rpc => "function",
            Kind::Field | Kind::Oneof => "property",
            Kind::Value => "constant",
        };
        known.insert(item.name.start, style);
    }
    let types: Vec<Span> = file.uses.iter().map(|u| u.span).collect();
    let mut styles: BTreeMap<&'static str, Vec<Span>> = BTreeMap::new();
    let mut next = 0;
    for token in &file.tokens {
        while types.get(next).is_some_and(|t| t.end <= token.span.start) {
            next += 1;
        }
        let in_type = types.get(next).is_some_and(|t| t.start <= token.span.start);
        let word = token.span.of(text);
        let style = match token.kind {
            TokenKind::Text => "string",
            TokenKind::Number => "number",
            TokenKind::Sign => continue,
            TokenKind::Word => match known.get(&token.span.start) {
                Some(style) => style,
                None if in_type => "type",
                None if KEYWORDS.contains(&word) || SCALARS.contains(&word) => "keyword",
                None if matches!(word, "true" | "false" | "inf" | "nan") => "constant",
                None => continue,
            },
        };
        styles.entry(style).or_default().push(token.span);
    }
    styles.insert("comment", file.comments.clone());
    styles
        .into_iter()
        .filter(|(_, spans)| !spans.is_empty())
        .map(|(style, spans)| Highlight {
            style,
            spans: spans.iter().flat_map(|s| [s.start, s.end]).collect(),
        })
        .collect()
}

fn outline(text: &str, file: &File) -> Vec<OutlineNode> {
    let mut children: Vec<Vec<OutlineNode>> = vec![Vec::new(); file.items.len()];
    let mut top = Vec::new();
    // What is in an item comes after it.
    for (index, item) in file.items.iter().enumerate().rev() {
        let mut inside = std::mem::take(&mut children[index]);
        inside.reverse();
        let number = item.number.map(|(n, _)| n.to_string());
        let node = OutlineNode {
            name: item.name.of(text).to_string(),
            detail: match item.kind {
                Kind::Value => number,
                _ => Some(item.detail.clone()).filter(|d| !d.is_empty()),
            },
            kind: match item.kind {
                Kind::Message | Kind::Extend => "class",
                Kind::Enum => "enum",
                Kind::Service => "interface",
                Kind::Rpc => "method",
                Kind::Field => "field",
                Kind::Oneof => "property",
                Kind::Value => "constant",
            },
            start: item.span.start,
            end: item.span.end,
            children: inside,
        };
        match item.parent {
            Some(parent) => children[parent].push(node),
            None => top.push(node),
        }
    }
    top.reverse();
    top
}

/// What a use has to stand for.
pub fn fits(kind: UseKind) -> fn(&Item) -> bool {
    match kind {
        UseKind::Type => |item| item.kind.is_type(),
        UseKind::Message => |item| item.kind == Kind::Message,
        UseKind::Extension => |item| item.kind == Kind::Field,
    }
}

struct Problems<'t> {
    text: &'t str,
    file: &'t File,
    found: Vec<Diagnostic>,
}

impl Problems<'_> {
    fn add(&mut self, span: Span, severity: &'static str, key: &'static str, params: Value) {
        self.found.push(Diagnostic {
            start: span.start,
            end: span.end,
            severity,
            key,
            params: params.as_object().cloned().unwrap_or_default(),
        });
    }

    /// The message an item in a choice belongs to is that of the choice.
    fn owner(&self, item: &Item) -> Option<usize> {
        let mut owner = item.parent?;
        while self.file.items[owner].kind == Kind::Oneof {
            owner = self.file.items[owner].parent?;
        }
        Some(owner)
    }

    fn names(&mut self) {
        let mut seen: HashMap<&str, ()> = HashMap::new();
        let file = self.file;
        for item in file.items.iter().filter(|i| i.kind != Kind::Extend) {
            if seen.insert(&item.full, ()).is_some() {
                let name = item.name.of(self.text);
                self.add(
                    item.name,
                    "error",
                    "protobuf.same-name",
                    json!({ "name": name }),
                );
            }
        }
    }

    fn numbers(&mut self) {
        let file = self.file;
        let mut seen: HashMap<(usize, i64), &str> = HashMap::new();
        for item in &file.items {
            let Some(owner) = self.owner(item) else {
                continue;
            };
            let holder = &file.items[owner];
            let name = item.name.of(self.text);
            if holder.reserved_names.iter().any(|r| r == name) {
                let params = json!({ "name": name });
                self.add(item.name, "error", "protobuf.reserved-name", params);
            }
            let Some((number, span)) = item.number else {
                continue;
            };
            let set_aside = |(from, to): &(i64, i64)| (*from..=*to).contains(&number);
            if holder.reserved.iter().any(set_aside) {
                let params = json!({ "number": number });
                self.add(span, "error", "protobuf.reserved-number", params);
            }
            let is_field = item.kind != Kind::Value;
            if is_field && !(1..=MAX_FIELD).contains(&number) {
                let params = json!({ "max": MAX_FIELD });
                self.add(span, "error", "protobuf.number-range", params);
            } else if is_field && (KEPT.0..=KEPT.1).contains(&number) {
                let params = json!({ "from": KEPT.0, "to": KEPT.1 });
                self.add(span, "error", "protobuf.number-kept", params);
            }
            match seen.get(&(owner, number)) {
                Some(other) if !holder.alias => {
                    let params = json!({ "number": number, "name": other });
                    self.add(span, "error", "protobuf.same-number", params);
                }
                Some(_) => {}
                None => {
                    seen.insert((owner, number), name);
                }
            }
        }
        // Only the old language lets an enum begin with another number.
        if file.syntax.as_deref().is_none_or(|s| s == "proto2") {
            return;
        }
        for (index, item) in file.items.iter().enumerate() {
            let mut values = file.items.iter().filter(|i| i.parent == Some(index));
            if item.kind == Kind::Enum
                && let Some((number, span)) = values.next().and_then(|v| v.number)
                && number != 0
            {
                self.add(span, "error", "protobuf.first-zero", json!({}));
            }
        }
    }

    /// Names nothing declares, imports without a file, and imports nothing is used of.
    fn uses(&mut self, world: &World) {
        let file = self.file;
        let current = world.current();
        let visible = world.visible(current);
        let names = Names::new(&visible.files);
        let mut everywhere = None;
        let mut used = Vec::new();
        let mut unknown_extension = false;
        for Use { kind, span, scope } in &file.uses {
            let name = span.of(self.text);
            if let Some(found) = names.resolve(scope, name, fits(*kind)) {
                used.push(found.proto.path.clone());
                continue;
            }
            unknown_extension |= *kind == UseKind::Extension;
            if *kind == UseKind::Extension || !visible.complete {
                continue;
            }
            let all = everywhere.get_or_insert_with(|| Names::new(&world.files));
            match all.resolve(scope, name, fits(*kind)) {
                Some(found) => {
                    let import = world.import_path(&found.proto.path);
                    let params = json!({ "name": name, "file": import });
                    self.add(*span, "error", "protobuf.not-imported", params);
                }
                None => {
                    let key = if *kind == UseKind::Message {
                        "protobuf.unknown-message"
                    } else {
                        "protobuf.unknown-type"
                    };
                    self.add(*span, "error", key, json!({ "name": name }));
                }
            }
        }
        for import in &file.imports {
            let params = json!({ "file": import.path });
            let Some(found) = world.imported(&current.path, import) else {
                // The compiler brings these.
                if !import.path.starts_with("google/protobuf/") {
                    self.add(import.span, "info", "protobuf.import-not-found", params);
                }
                continue;
            };
            let brings = world.visible(&found);
            let is_used = |path: &std::path::PathBuf| brings.files.iter().any(|f| f.path == *path);
            if !import.public && !unknown_extension && !used.iter().any(is_used) {
                self.add(
                    import.statement,
                    "warning",
                    "protobuf.unused-import",
                    params,
                );
            }
        }
    }
}

fn problems(text: &str, file: &File, world: Option<&World>) -> Vec<Diagnostic> {
    let mut problems = Problems {
        text,
        file,
        found: Vec::new(),
    };
    for mistake in &file.mistakes {
        let params = json!({ "name": mistake.name });
        problems.add(mistake.span, "error", mistake.key, params);
    }
    problems.names();
    problems.numbers();
    if let Some(world) = world {
        problems.uses(world);
    }
    let mut found = problems.found;
    found.sort_by_key(|d| (d.start, d.end));
    found
}

/// The structure of `text`, read as `file`; with `world`, what it imports is looked at too.
pub fn analyze(text: &str, file: &File, world: Option<&World>) -> Structure {
    let lines = |span: &Span| span.of(text).contains('\n');
    let mut folds: Vec<Span> = file.items.iter().filter_map(|i| i.body).collect();
    let mut ranges: Vec<Span> = file.items.iter().flat_map(|i| [i.span, i.name]).collect();
    ranges.extend(&folds);
    ranges.extend(file.uses.iter().map(|u| u.span));
    // Comments on lines one after the other fold together.
    let mut block: Option<Span> = None;
    for &comment in &file.comments {
        let next = block.filter(|b| {
            let between = &text[b.end..comment.start];
            between.trim().is_empty() && between.matches('\n').count() == 1
        });
        folds.extend(block.filter(|_| next.is_none()));
        block = Some(next.map_or(comment, |b| b.to(comment)));
    }
    folds.extend(block);
    if let (Some(first), Some(last)) = (file.imports.first(), file.imports.last()) {
        folds.push(first.statement.to(last.statement));
    }
    folds.retain(lines);
    folds.sort_unstable();
    ranges.sort_unstable();
    ranges.dedup();
    Structure {
        folds,
        outline: outline(text, file),
        ranges,
        diagnostics: problems(text, file, world),
        highlights: highlights(text, file),
    }
}

#[cfg(test)]
#[path = "structure_test.rs"]
mod tests;
