//! Completion, places, hover and renaming in a file.

use std::path::Path;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::parse::{File, Item, Kind, SCALARS, Span, Token, TokenKind};
use crate::project::{Found, Names, Proto, World, parts};
use crate::structure::fits;

/// What the compiler brings, and the files they are in below `google/protobuf`.
const WELL_KNOWN: &[(&str, &str)] = &[
    ("Any", "any"),
    ("BoolValue", "wrappers"),
    ("BytesValue", "wrappers"),
    ("DoubleValue", "wrappers"),
    ("Duration", "duration"),
    ("Empty", "empty"),
    ("FieldMask", "field_mask"),
    ("FloatValue", "wrappers"),
    ("Int32Value", "wrappers"),
    ("Int64Value", "wrappers"),
    ("ListValue", "struct"),
    ("StringValue", "wrappers"),
    ("Struct", "struct"),
    ("Timestamp", "timestamp"),
    ("UInt32Value", "wrappers"),
    ("UInt64Value", "wrappers"),
    ("Value", "struct"),
];
const FILE_OPTIONS: &[&str] = &[
    "java_package",
    "java_multiple_files",
    "java_outer_classname",
    "go_package",
    "csharp_namespace",
    "objc_class_prefix",
    "php_namespace",
    "ruby_package",
    "optimize_for",
    "cc_enable_arenas",
    "deprecated",
];
const FIELD_OPTIONS: &[&str] = &["deprecated", "json_name", "packed", "default"];
const LABELS: &[&str] = &["optional", "repeated", "required"];

/// Something a name stands for.
#[derive(Debug, Clone)]
pub struct Symbol {
    pub found: Found,
    /// The name at the cursor.
    pub at: Span,
}

/// The item of the first file, or of one it sees, that is named at `offset`.
pub fn symbol(world: &World, offset: usize) -> Option<Symbol> {
    let current = world.current();
    let items = &current.file.items;
    // An extension names what it extends.
    let declared = |i: &Item| i.kind != Kind::Extend && i.name.touches(offset);
    if let Some(index) = items.iter().position(declared) {
        return Some(Symbol {
            found: Found {
                proto: Arc::clone(current),
                index,
            },
            at: items[index].name,
        });
    }
    let used = current.file.uses.iter().find(|u| u.span.touches(offset))?;
    let visible = world.visible(current);
    let own = Names::new(&visible.files);
    let name = used.span.of(&current.text);
    // One of a file not imported yet is still one.
    let all = Names::new(&world.files);
    let resolve = |names: &Names| names.resolve(&used.scope, name, fits(used.kind)).cloned();
    let names = [own, all];
    let found = names.iter().find_map(resolve)?;
    let written = parts(&current.text, used.span, &found.item().full);
    let (at, full) = written.into_iter().find(|(span, _)| span.touches(offset))?;
    let found = names.iter().find_map(|names| names.get(&full))?.clone();
    Some(Symbol { found, at })
}

/// Where what is at `offset` is declared: the file and the name in it.
pub fn definition(world: &World, offset: usize) -> Option<(Arc<Proto>, Span)> {
    let current = world.current();
    let import = current.file.imports.iter().find(|i| i.span.touches(offset));
    if let Some(import) = import {
        let found = world.imported(&current.path, import)?;
        return Some((found, Span { start: 0, end: 0 }));
    }
    let found = symbol(world, offset)?.found;
    let name = found.item().name;
    Some((found.proto, name))
}

/// Every place in the project that names what `target` is, its declaration first.
pub fn references(world: &World, target: &Found) -> Vec<(Arc<Proto>, Vec<Span>)> {
    let item = target.item();
    let simple = item.name.of(&target.proto.text);
    let mut found = Vec::new();
    let mut files: Vec<Arc<Proto>> = world.files.clone();
    if !files.iter().any(|f| f.path == target.proto.path) {
        files.push(Arc::clone(&target.proto));
    }
    for proto in files {
        let mut places = Vec::new();
        let declares = proto.path == target.proto.path;
        if declares {
            places.push(item.name);
        }
        if proto.text.contains(simple) {
            let visible = world.visible(&proto);
            if visible.files.iter().any(|f| f.path == target.proto.path) {
                let names = Names::new(&visible.files);
                for used in &proto.file.uses {
                    let name = used.span.of(&proto.text);
                    let Some(stands) = names.resolve(&used.scope, name, fits(used.kind)) else {
                        continue;
                    };
                    // Two files may declare the same name without seeing each other.
                    if stands.proto.path != target.proto.path {
                        continue;
                    }
                    let written = parts(&proto.text, used.span, &stands.item().full);
                    let named = written.into_iter().filter(|(_, full)| *full == item.full);
                    places.extend(named.map(|(span, _)| span));
                }
            }
        }
        if !places.is_empty() {
            places.sort_unstable();
            places.dedup();
            found.push((proto, places));
        }
    }
    found
}

/// The comment before a declaration, or after it on its line, without its signs.
fn said(proto: &Proto, item: &Item) -> String {
    let text = &proto.text;
    let mut lines: Vec<String> = Vec::new();
    let mut start = item.span.start;
    let clean = |comment: Span| -> Vec<String> {
        let comment = comment.of(text);
        let inner = comment.trim_start_matches("/*").trim_end_matches("*/");
        let signs = |line: &str| {
            let line = line.trim().trim_start_matches("//");
            let line = line.trim_start_matches('*').trim_end();
            line.strip_prefix(' ').unwrap_or(line).to_string()
        };
        inner.lines().map(signs).collect()
    };
    for &comment in proto.file.comments.iter().rev() {
        if comment.end > start {
            continue;
        }
        let between = &text[comment.end..start];
        let line = text[..comment.start].rfind('\n').map_or(0, |n| n + 1);
        let alone = text[line..comment.start].trim().is_empty();
        if !between.trim().is_empty() || between.matches('\n').count() > 1 || !alone {
            break;
        }
        lines.splice(0..0, clean(comment));
        start = comment.start;
    }
    if lines.is_empty() {
        let end = item.body.map_or(item.span.end, |body| body.start);
        let beside =
            proto.file.comments.iter().find(|c| {
                c.start >= end && text[end..c.start].chars().all(|c| c == ' ' || c == '\t')
            });
        lines.extend(beside.into_iter().flat_map(|c| clean(*c)));
    }
    lines.join("\n").trim().to_string()
}

/// The most lines of a declaration shown.
const SHOWN: usize = 30;

/// The declaration of what is at `offset`, and what its file says of it.
pub fn hover(world: &World, offset: usize) -> Option<(String, Span)> {
    let Symbol { found, at } = symbol(world, offset)?;
    let item = found.item();
    let text = &found.proto.text;
    let from = text[..item.span.start].rfind('\n').map_or(0, |n| n + 1);
    let indent = &text[from..item.span.start];
    let lines = item.span.of(text).lines();
    let mut code: Vec<&str> = lines.map(|l| l.strip_prefix(indent).unwrap_or(l)).collect();
    if code.len() > SHOWN {
        code.truncate(SHOWN);
        code.push("…");
    }
    let mut markdown = format!("```protobuf\n{}\n```\n\n`{}`", code.join("\n"), item.full);
    let said = said(&found.proto, item);
    if !said.is_empty() {
        markdown.push_str(&format!("\n\n{said}"));
    }
    Some((markdown, at))
}

fn item(label: &str, kind: &str, insert: &str, span: Span) -> Value {
    json!({
        "label": label, "kind": kind, "insert": insert, "start": span.start, "end": span.end,
    })
}

fn words(words: &[&str], after: &str, kind: &str, span: Span) -> Vec<Value> {
    let one = |word: &&str| item(word, kind, &format!("{word}{after}"), span);
    words.iter().map(one).collect()
}

/// The shortest way to write `full` in `scope`.
fn shortest(names: &Names, scope: &str, target: &Found) -> String {
    let full = &target.item().full;
    let starts = full.match_indices('.').map(|(dot, _)| dot + 1);
    let mut tails: Vec<&str> = std::iter::once(0)
        .chain(starts)
        .map(|at| &full[at..])
        .collect();
    tails.reverse();
    let same = |tail: &&&str| {
        let found = names.resolve(scope, tail, |item| item.kind.is_type());
        found.is_some_and(|found| found.item().full == *full)
    };
    tails
        .iter()
        .find(same)
        .map_or_else(|| format!(".{full}"), |tail| (*tail).to_string())
}

/// The statement importing `path`, as an edit.
fn import(file: &File, text: &str, path: &str) -> Value {
    let line = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let statement = format!("import \"{path}\";");
    let insert = match (file.head, file.imports.is_empty()) {
        (0, _) => format!("{statement}{line}{line}"),
        (_, true) => format!("{line}{line}{statement}"),
        (_, false) => format!("{line}{statement}"),
    };
    json!({ "start": file.head, "end": file.head, "insert": insert })
}

/// The types that can be written at `span` in `scope`; with `messages` those a call can take.
fn types(world: &World, scope: &str, span: Span, messages: bool) -> Vec<Value> {
    let current = world.current();
    let visible = world.visible(current);
    let own = Names::new(&visible.files);
    let dotted = span.of(&current.text).contains('.');
    let mut items = if messages || dotted {
        Vec::new()
    } else {
        words(SCALARS, " ", "keyword", span)
    };
    let mut offer = |found: &Found, edit: Option<String>| {
        let declared = found.item();
        if !declared.kind.is_type() || messages && declared.kind != Kind::Message {
            return;
        }
        let name = declared.name.of(&found.proto.text);
        let written = match edit {
            None => shortest(&own, scope, found),
            Some(_) => {
                let package = &current.file.package;
                let prefix = format!("{package}.");
                let near = declared.full.strip_prefix(&prefix);
                near.filter(|_| !package.is_empty())
                    .unwrap_or(&declared.full)
                    .to_string()
            }
        };
        let kind = if declared.kind == Kind::Enum {
            "enum"
        } else {
            "class"
        };
        let after = if messages { "" } else { " " };
        let mut made = item(name, kind, &format!("{written}{after}"), span);
        made["detail"] = json!(declared.full);
        // What has been typed so far may be the start of its package.
        made["filter"] = json!(if dotted { &written } else { name });
        if let Some(path) = edit {
            made["edits"] = json!([import(&current.file, &current.text, &path)]);
        }
        items.push(made);
    };
    let mut known: Vec<&Found> = own.iter().collect();
    let far = |found: &Found| found.proto.path != current.path;
    known.sort_by(|a, b| (far(a), &a.item().full).cmp(&(far(b), &b.item().full)));
    for found in known {
        offer(found, None);
    }
    let all = Names::new(&world.files);
    let mut others: Vec<&Found> = all.iter().collect();
    others.sort_by(|a, b| a.item().full.cmp(&b.item().full));
    for found in others {
        if own.get(&found.item().full).is_none() && found.item().kind.is_type() {
            offer(found, Some(world.import_path(&found.proto.path)));
        }
    }
    for (name, file) in WELL_KNOWN {
        let full = format!("google.protobuf.{name}");
        if own.get(&full).is_some() || all.get(&full).is_some() {
            continue;
        }
        let path = format!("google/protobuf/{file}.proto");
        let after = if messages { "" } else { " " };
        let mut made = item(name, "class", &format!("{full}{after}"), span);
        made["detail"] = json!(full);
        made["filter"] = json!(if dotted { full.as_str() } else { name });
        if !current.file.imports.iter().any(|i| i.path == path) {
            made["edits"] = json!([import(&current.file, &current.text, &path)]);
        }
        items.push(made);
    }
    items
}

/// The files an import can name.
fn importable(world: &World, span: Span) -> Vec<Value> {
    let current = world.current();
    let mut paths: Vec<String> = world.files[1..]
        .iter()
        .map(|file| world.import_path(&file.path))
        .collect();
    let mut brought: Vec<String> = WELL_KNOWN
        .iter()
        .map(|(_, file)| format!("google/protobuf/{file}.proto"))
        .collect();
    paths.sort();
    brought.sort();
    paths.extend(brought);
    paths.dedup();
    let taken = |path: &String| {
        let mut imports = current.file.imports.iter();
        imports.any(|i| i.path == *path && !i.span.touches(span.end))
    };
    paths.retain(|path| !taken(path));
    paths
        .iter()
        .map(|path| item(path, "file", path, span))
        .collect()
}

/// The number after the largest of the message or enum around `offset` that is not set aside.
fn next_number(file: &File, holder: usize) -> i64 {
    let mut owner = holder;
    while file.items[owner].kind == Kind::Oneof {
        let Some(parent) = file.items[owner].parent else {
            break;
        };
        owner = parent;
    }
    let inside = |item: &&Item| {
        let mut parent = item.parent;
        while let Some(at) = parent.filter(|at| file.items[*at].kind == Kind::Oneof) {
            parent = file.items[at].parent;
        }
        parent == Some(owner)
    };
    let numbers = file.items.iter().filter(inside).filter_map(|i| i.number);
    let first = i64::from(file.items[owner].kind != Kind::Enum);
    let mut next = numbers
        .map(|(n, _)| n + 1)
        .max()
        .unwrap_or(first)
        .max(first);
    while let Some((_, end)) = file.items[owner]
        .reserved
        .iter()
        .find(|(from, to)| (*from..=*to).contains(&next))
    {
        if *end == i64::MAX {
            break;
        }
        next = end + 1;
    }
    next
}

/// What can be written at `offset`.
pub fn complete(world: &World, offset: usize) -> Vec<Value> {
    let current = world.current();
    let (text, file) = (&current.text, &current.file);
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let in_comment = |c: &Span| {
        let line = c.of(text).starts_with("//");
        c.start < offset && (offset < c.end || line && offset == c.end)
    };
    if file.comments.iter().any(in_comment) {
        return Vec::new();
    }
    let word = |token: &Token| token.span.of(text);
    let quoted =
        |t: &Token| t.kind == TokenKind::Text && t.span.start < offset && offset <= t.span.end;
    if let Some(at) = file.tokens.iter().position(quoted) {
        let before = at.checked_sub(1).map(|at| word(&file.tokens[at]));
        let token = file.tokens[at].span;
        let closed = token.end > token.start + 1 && text[..token.end].ends_with(['"', '\'']);
        if offset == token.end && closed || !matches!(before, Some("import" | "public" | "weak")) {
            return Vec::new();
        }
        let end = token.end - usize::from(closed);
        let start = token.start + 1;
        return importable(world, Span { start, end });
    }
    let named = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let start = text[..offset].trim_end_matches(named).len();
    let span = Span { start, end: offset };
    let before: Vec<&str> = file
        .tokens
        .iter()
        .take_while(|t| t.span.start < start)
        .map(word)
        .collect();
    let ends = |w: &&str| matches!(*w, ";" | "{" | "}");
    let from = before.iter().rposition(ends).map_or(0, |at| at + 1);
    let statement = &before[from..];
    let around = |i: &&Item| i.body.is_some_and(|b| b.start <= start && offset <= b.end);
    let holder = file.items.iter().rposition(|i| around(&i));
    let kind = holder.map(|at| file.items[at].kind);
    // The scope names are looked for in from here.
    let mut message = holder;
    while let Some(at) = message.filter(|at| file.items[*at].kind != Kind::Message) {
        message = file.items[at].parent;
    }
    let scope = message.map_or(file.package.as_str(), |at| file.items[at].full.as_str());
    let keywords = |list: &[&str]| words(list, " ", "keyword", span);
    let in_message = matches!(kind, Some(Kind::Message | Kind::Oneof | Kind::Extend));
    match statement {
        ["syntax" | "edition", "="] => {
            return words(&["\"proto3\"", "\"proto2\""], ";", "value", span);
        }
        ["option"] => {
            let names = if kind.is_none() {
                FILE_OPTIONS
            } else {
                &["deprecated"]
            };
            return words(names, " = ", "property", span);
        }
        ["option", ..] => return Vec::new(),
        _ => {}
    }
    let open = statement.iter().rposition(|w| *w == "[");
    if let Some(open) = open
        && !statement[open..].contains(&"]")
    {
        let starts = matches!(statement.last(), Some(&("[" | ",")));
        return if starts && (in_message || kind == Some(Kind::Enum)) {
            words(FIELD_OPTIONS, " = ", "property", span)
        } else {
            Vec::new()
        };
    }
    if let Some(at) = holder
        && statement.last() == Some(&"=")
        && (in_message || kind == Some(Kind::Enum))
        && span.start == span.end
    {
        let next = next_number(file, at).to_string();
        return vec![item(&next, "value", &next, span)];
    }
    let old = file.syntax.as_deref().is_none_or(|s| s == "proto2");
    match (kind, statement) {
        (None, []) => keywords(&[
            "syntax", "package", "import", "option", "message", "enum", "service", "extend",
        ]),
        (None, ["import"]) => keywords(&["public", "weak"]),
        (Some(Kind::Service), []) => keywords(&["rpc", "option"]),
        (Some(Kind::Rpc), []) => keywords(&["option"]),
        (Some(Kind::Enum), []) => keywords(&["option", "reserved"]),
        (Some(Kind::Service), [.., "("]) => {
            let mut items = types(world, scope, span, true);
            items.extend(keywords(&["stream"]));
            items
        }
        (Some(Kind::Service), [.., "(", "stream"]) => types(world, scope, span, true),
        (Some(Kind::Service), [.., ")"]) if !statement.contains(&"returns") => {
            vec![item("returns", "keyword", "returns (", span)]
        }
        (None, ["extend"]) => types(world, scope, span, true),
        (_, []) if in_message => {
            let mut items = types(world, scope, span, false);
            items.extend(keywords(if old { LABELS } else { &LABELS[..2] }));
            items.push(item("map", "keyword", "map<", span));
            if kind == Some(Kind::Message) {
                items.extend(keywords(&[
                    "message", "enum", "oneof", "reserved", "option",
                ]));
            }
            items
        }
        (_, ["optional" | "repeated" | "required"] | [.., "map", "<", _, ","]) if in_message => {
            types(world, scope, span, false)
        }
        // A key is a whole number, a text or a truth.
        (_, [.., "map", "<"]) if in_message => words(&SCALARS[2..14], "", "keyword", span),
        _ => Vec::new(),
    }
}

/// `{start, end, name}`, `{problem}` or null.
pub fn prepare_rename(world: &World, offset: usize) -> Value {
    let Some(Symbol { found, at }) = symbol(world, offset) else {
        return Value::Null;
    };
    if !world.files.iter().any(|f| f.path == found.proto.path) {
        return json!({ "problem": "rename.not-in-project" });
    }
    let name = at.of(&world.current().text);
    json!({ "start": at.start, "end": at.end, "name": name })
}

fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The change set that names what is at `offset` `name`; `{problem}` or null.
pub fn rename(world: &World, offset: usize, name: &str) -> Value {
    let Some(Symbol { found, .. }) = symbol(world, offset) else {
        return Value::Null;
    };
    if !world.files.iter().any(|f| f.path == found.proto.path) {
        return json!({ "problem": "rename.not-in-project" });
    }
    if !is_name(name) {
        return json!({ "problem": "rename.invalid-name" });
    }
    let target = found.item();
    let old = target.name.of(&found.proto.text);
    let at = |path: &Path, span: Span, severity: &str, key: &str, params: Value| {
        json!({
            "severity": severity, "key": key, "params": params,
            "path": path, "start": span.start, "end": span.end,
        })
    };
    let mut conflicts = Vec::new();
    let outer = target.full.rsplit_once('.').map_or("", |(outer, _)| outer);
    let next = if outer.is_empty() {
        name.to_string()
    } else {
        format!("{outer}.{name}")
    };
    if let Some(taken) = Names::new(&world.files).get(&next).filter(|_| name != old) {
        let params = json!({ "name": name });
        let place = taken.item().name;
        conflicts.push(at(
            &taken.proto.path,
            place,
            "error",
            "rename.exists",
            params,
        ));
    }
    // What goes over the wire by number stays; what goes by name does not.
    let key = match target.kind {
        Kind::Service | Kind::Rpc => "rename.address",
        _ => "rename.generated",
    };
    let params = json!({ "name": old });
    conflicts.push(at(&found.proto.path, target.name, "warning", key, params));
    let edits = |spans: Vec<Span>| -> Vec<Value> {
        let edit = |s: Span| json!({ "start": s.start, "end": s.end, "old": old, "text": name, "category": "code" });
        spans.into_iter().map(edit).collect()
    };
    let changes: Vec<Value> = references(world, &found)
        .into_iter()
        .map(|(proto, spans)| json!({ "path": proto.path, "kind": "edit", "edits": edits(spans) }))
        .collect();
    json!({
        "title": "rename.title",
        "titleParams": { "from": old, "to": name },
        "changes": changes,
        "conflicts": conflicts,
    })
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
