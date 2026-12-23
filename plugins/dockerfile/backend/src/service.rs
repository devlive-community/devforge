//! Completion, places and hover in a Dockerfile.

use serde_json::{Value, json};

use crate::names::{Target, all, visible};
use crate::parse::{Dockerfile, Instruction, Span, parse};
use crate::words::INSTRUCTIONS;

/// The name at `offset` that stands for something, and what.
fn target(text: &str, file: &Dockerfile, offset: usize) -> Option<(Span, Target)> {
    all(text, file)
        .into_iter()
        .find(|(span, _)| span.touches(offset))
}

/// The name in the declaration of `target`.
fn declared(file: &Dockerfile, target: Target) -> Option<Span> {
    match target {
        Target::Stage(number) => file.stages.get(number)?.name,
        Target::Variable(span) => Some(span),
    }
}

/// Where what is at `offset` is declared.
pub fn definition(text: &str, offset: usize) -> Option<Span> {
    let file = parse(text);
    let (_, target) = target(text, &file, offset)?;
    declared(&file, target)
}

/// Every place that names what is at `offset`, its declaration among them.
pub fn references(text: &str, offset: usize) -> Vec<Span> {
    let file = parse(text);
    let Some((_, wanted)) = target(text, &file, offset) else {
        return Vec::new();
    };
    all(text, &file)
        .into_iter()
        .filter(|(_, target)| *target == wanted)
        .map(|(span, _)| span)
        .collect()
}

/// The form of the instruction at `offset`, or the declaration of the name there.
pub fn hover(text: &str, offset: usize) -> Option<(String, Span)> {
    let file = parse(text);
    let block = |code: &str| format!("```dockerfile\n{code}\n```");
    for instruction in &file.instructions {
        let (name, inner, _) = instruction.work(text);
        for (name, keyword) in [(&name, inner), (&instruction.name, instruction.keyword)] {
            if keyword.touches(offset)
                && let Some(known) = INSTRUCTIONS.iter().find(|known| known.name == name)
            {
                return Some((block(known.form), keyword));
            }
        }
    }
    let (at, target) = target(text, &file, offset)?;
    let name = declared(&file, target)?;
    let holds = |i: &&Instruction| i.span.start <= name.start && name.end <= i.span.end;
    let instruction = file.instructions.iter().find(holds)?;
    Some((block(instruction.span.of(text)), at))
}

fn item(label: &str, kind: &str, insert: &str, detail: &str, span: Span) -> Value {
    json!({
        "label": label, "kind": kind, "insert": insert, "detail": detail,
        "start": span.start, "end": span.end,
    })
}

fn instructions(span: Span) -> Vec<Value> {
    INSTRUCTIONS
        .iter()
        // Replaced by LABEL long ago.
        .filter(|known| known.name != "MAINTAINER")
        .map(|known| {
            let insert = format!("{} ", known.name);
            item(known.name, "keyword", &insert, known.form, span)
        })
        .collect()
}

/// The stages before that of `instruction`; those without a name by their number.
fn stages(text: &str, file: &Dockerfile, instruction: &Instruction, span: Span) -> Vec<Value> {
    let before = instruction.stage.unwrap_or(0);
    let named = instruction.name == "FROM";
    file.stages[..before]
        .iter()
        .enumerate()
        .filter(|(_, stage)| stage.name.is_some() || !named)
        .map(|(number, stage)| {
            let name = stage
                .name
                .map_or_else(|| number.to_string(), |n| n.of(text).to_string());
            let from = file.instructions[stage.from].span.of(text);
            item(&name, "module", &name, from, span)
        })
        .collect()
}

/// What can be written at `offset`.
pub fn complete(text: &str, offset: usize) -> Vec<Value> {
    if !text.is_char_boundary(offset) {
        return Vec::new();
    }
    let file = parse(text);
    let inside = |span: &Span| span.start < offset && offset <= span.end;
    if file.comments.iter().any(inside) {
        return Vec::new();
    }
    let start = text[..offset].rfind(char::is_whitespace).map_or(0, |at| {
        at + text[at..].chars().next().map_or(1, char::len_utf8)
    });
    let word = Span { start, end: offset };
    // The instruction the cursor is in, or right after on its line.
    let at = file.instructions.iter().rposition(|i| {
        i.span.start < offset && (offset <= i.span.end || !text[i.span.end..offset].contains('\n'))
    });
    let Some((at, instruction)) = at.map(|at| (at, &file.instructions[at])) else {
        return instructions(word);
    };
    if inside(&instruction.keyword) {
        return instructions(Span {
            start: instruction.keyword.start,
            end: offset,
        });
    }
    if instruction.heredocs.iter().any(|h| inside(&h.body)) {
        return Vec::new();
    }
    let (name, keyword, words) = instruction.work(text);
    let typed = word.of(text);
    if instruction.name == "ONBUILD"
        && (words.is_empty() && offset <= keyword.end || keyword == instruction.keyword)
    {
        return instructions(word);
    }
    // `$NAME` or `${NAME`, up to the cursor.
    if let Some(dollar) = typed.rfind('$') {
        let rest = &typed[dollar + 1..];
        let braced = rest.starts_with('{');
        let part = rest.strip_prefix('{').unwrap_or(rest);
        if part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            let span = Span {
                start: offset - part.len(),
                end: offset,
            };
            let close = braced && !text[offset..].starts_with('}');
            return visible(text, &file, at)
                .into_iter()
                .map(|declared| {
                    let name = declared.of(text);
                    let insert = format!("{name}{}", if close { "}" } else { "" });
                    let line = text[declared.start..].lines().next().unwrap_or(name);
                    item(name, "variable", &insert, line, span)
                })
                .collect();
        }
    }
    let before: Vec<&str> = words
        .iter()
        .filter(|w| w.end <= start)
        .map(|w| w.of(text))
        .collect();
    let options = before.iter().all(|w| w.starts_with("--"));
    let source = ["--from=", ",from="]
        .iter()
        .find_map(|flag| Some(start + typed.rfind(flag)? + flag.len()))
        .filter(|_| options && typed.starts_with("--"));
    if let Some(from) = source {
        let span = Span {
            start: from,
            end: offset,
        };
        return stages(text, &file, instruction, span);
    }
    if options && typed.starts_with('-') {
        return INSTRUCTIONS
            .iter()
            .filter(|known| known.name == name)
            .flat_map(|known| known.options)
            .map(|option| item(option.trim_end_matches('='), "property", option, "", word))
            .collect();
    }
    match (name.as_str(), options) {
        ("FROM", true) => stages(text, &file, instruction, word),
        ("FROM", false) if before.iter().filter(|w| !w.starts_with("--")).count() == 1 => {
            vec![item("AS", "keyword", "AS ", "", word)]
        }
        ("HEALTHCHECK", true) => ["CMD ", "NONE"]
            .map(|word_| item(word_.trim(), "keyword", word_, "", word))
            .to_vec(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
#[path = "service_test.rs"]
mod tests;
