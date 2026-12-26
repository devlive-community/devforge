//! What the editor shows of a file: colors, folds, the outline, selection ranges and problems.

use std::collections::{BTreeMap, HashMap};

use serde_json::{Value, json};

use crate::file::{File, Kind, Span, TokenKind};

fn outline(file: &File) -> Vec<Value> {
    let mut children: Vec<Vec<Value>> = vec![Vec::new(); file.decls.len()];
    let mut top = Vec::new();
    // What is in a declaration comes after it.
    for (index, decl) in file.decls.iter().enumerate().rev() {
        let mut inside = std::mem::take(&mut children[index]);
        inside.reverse();
        let detail = if decl.kind.is_called() {
            let types = decl
                .params
                .iter()
                .map(|p| p.ty.as_deref().unwrap_or(&p.name));
            let given = decl.ty.as_ref().map(|ty| format!(": {ty}"));
            let types: Vec<&str> = types.collect();
            Some(format!(
                "({}){}",
                types.join(", "),
                given.unwrap_or_default()
            ))
        } else {
            decl.ty.clone()
        };
        let node = json!({
            "name": file.name(decl),
            "detail": detail,
            "kind": match decl.kind {
                Kind::Class | Kind::Struct | Kind::Trait => "class",
                Kind::Interface => "interface",
                Kind::Enum => "enum",
                Kind::Function => "function",
                Kind::Method => "method",
                Kind::Constructor => "constructor",
                Kind::Property => "property",
                Kind::Field => "field",
                Kind::Constant | Kind::Case => "constant",
            },
            "start": decl.span.start,
            "end": decl.span.end,
            "children": inside,
        });
        match decl.parent {
            Some(parent) => children[parent].push(node),
            None => top.push(node),
        }
    }
    top.reverse();
    top
}

fn highlights(file: &File) -> Vec<Value> {
    let dialect = file.dialect;
    let mut known: HashMap<usize, &'static str> = HashMap::new();
    for decl in &file.decls {
        let style = match decl.kind {
            kind if kind.is_type() => "type",
            kind if kind.is_called() => "function",
            Kind::Constant | Kind::Case => "constant",
            _ => "property",
        };
        known.insert(decl.name.start, style);
    }
    let mut styles: BTreeMap<&'static str, Vec<Span>> = BTreeMap::new();
    let member = |sign: &str| dialect.on_object.contains(&sign) || dialect.on_type.contains(&sign);
    let mut annotated = 0;
    for (index, token) in file.tokens.iter().enumerate() {
        let word = token.span.of(&file.text);
        let before = index.checked_sub(1).map_or("", |at| file.at(at));
        let next = file.at(index + 1);
        if word == "#[" {
            annotated = file.after(index);
        }
        let style = match token.kind {
            TokenKind::Text => "string",
            TokenKind::Number => "number",
            TokenKind::Sign => continue,
            _ if known.contains_key(&token.span.start) => known[&token.span.start],
            TokenKind::Variable if word == dialect.this => "keyword",
            TokenKind::Variable => "variable",
            TokenKind::Word if index < annotated => "annotation",
            TokenKind::Word if member(before) => {
                if next == "(" {
                    "function"
                } else if word.starts_with(char::is_uppercase) && dialect.bare_members {
                    // `Shop.Order`: a type or a property, told apart by nothing here.
                    "property"
                } else if dialect.on_type.contains(&before) && word != "class" {
                    "constant"
                } else if word == "class" {
                    "keyword"
                } else {
                    "property"
                }
            }
            TokenKind::Word if dialect.constants.contains(&word) => "constant",
            TokenKind::Word if dialect.keywords.contains(&word) => "keyword",
            TokenKind::Word if dialect.scalars.contains(&word) => "keyword",
            TokenKind::Word if dialect.own.contains(&word) || word == dialect.base => "keyword",
            TokenKind::Word if word == dialect.this => "keyword",
            TokenKind::Word if before == "new" => "type",
            TokenKind::Word if next == "(" => "function",
            TokenKind::Word => {
                let last = word.rsplit(dialect.separator).next().unwrap_or(word);
                let constant = last.len() > 1 && !last.contains(char::is_lowercase);
                match last.starts_with(char::is_uppercase) {
                    true if constant && !dialect.bare_members => "constant",
                    true => "type",
                    // In the hole of a string it is not the string's.
                    false if dialect.bare_members => "variable",
                    false => continue,
                }
            }
        };
        styles.entry(style).or_default().push(token.span);
    }
    for (span, style) in &file.extra {
        styles.entry(style).or_default().push(*span);
    }
    styles.entry("comment").or_default().extend(&file.comments);
    styles
        .into_iter()
        .filter(|(_, spans)| !spans.is_empty())
        .map(|(style, mut spans)| {
            spans.sort_unstable();
            let spans: Vec<usize> = spans.iter().flat_map(|s| [s.start, s.end]).collect();
            json!({ "style": style, "spans": spans })
        })
        .collect()
}

/// What the structure point's `analyze` answers.
pub fn analyze(file: &File) -> Value {
    let text = &file.text;
    let mut folds: Vec<Span> = Vec::new();
    for (index, pair) in file.pairs.iter().enumerate() {
        if pair.is_some_and(|pair| pair > index) {
            folds.push(file.block(index));
        }
    }
    let mut ranges: Vec<Span> = file.decls.iter().flat_map(|d| [d.span, d.name]).collect();
    ranges.extend(&folds);
    // Comments on lines one after the other fold together.
    let mut block: Option<Span> = None;
    for &comment in &file.comments {
        let next = block.filter(|b| {
            let between = &text[b.end..comment.start];
            between.trim().is_empty() && between.matches('\n').count() == 1
        });
        folds.extend(block.filter(|_| next.is_none()));
        block = Some(next.map_or(comment, |b| Span::new(b.start, comment.end)));
    }
    folds.extend(block);
    if let (Some(first), Some(last)) = (file.imports.first(), file.imports.last()) {
        folds.push(Span::new(first.statement.start, last.statement.end));
    }
    folds.retain(|span| span.of(text).contains('\n'));
    folds.sort_unstable();
    folds.dedup();
    ranges.sort_unstable();
    ranges.dedup();
    let diagnostics: Vec<Value> = file
        .mistakes
        .iter()
        .map(|mistake| {
            json!({
                "start": mistake.span.start, "end": mistake.span.end, "severity": "error",
                "key": mistake.key, "params": { "name": mistake.name },
            })
        })
        .collect();
    json!({
        "folds": folds,
        "outline": outline(file),
        "ranges": ranges,
        "diagnostics": diagnostics,
        "highlights": highlights(file),
    })
}
