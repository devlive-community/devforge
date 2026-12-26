//! The targets of a makefile, read without running make.

use crate::Entry;

/// What may stand between a target's colon and the variable set for it alone.
const MODIFIERS: &[&str] = &["export", "override", "private", "unexport"];

/// Whether `rest`, after a target's colon, sets a variable (`test: MODE = fast`).
fn sets_variable(rest: &str) -> bool {
    let mut rest = rest.trim_start();
    while let Some(word) = rest.split_whitespace().next()
        && MODIFIERS.contains(&word)
    {
        rest = rest[word.len()..].trim_start();
    }
    let name = rest.find(|c: char| !(c.is_alphanumeric() || "_-.".contains(c)));
    let Some(end) = name.filter(|end| *end > 0) else {
        return false;
    };
    let sign = rest[end..].trim_start();
    ["=", ":=", "::=", ":::=", "?=", "+=", "!="]
        .iter()
        .any(|s| sign.starts_with(s))
}

/// The names before the colon of a rule, and what is after it; `None` for other lines.
fn rule(line: &str) -> Option<(&str, &str)> {
    let code = line.split('#').next()?;
    let mut depth = 0usize;
    let mut colon = None;
    for (at, c) in code.char_indices() {
        match c {
            '(' | '{' => depth += 1,
            ')' | '}' => depth = depth.saturating_sub(1),
            // `A = b:c` is no rule.
            '=' if depth == 0 => return None,
            ':' if depth == 0 => {
                // `C:/file` on Windows.
                if code[at + 1..].starts_with(['/', '\\']) {
                    continue;
                }
                colon = Some(at);
                break;
            }
            _ => {}
        }
    }
    let at = colon?;
    let rest = code[at + 1..].trim_start_matches(':');
    // `A := b`, `A ::= b`.
    if rest.starts_with('=') {
        return None;
    }
    Some((&code[..at], rest))
}

/// What a comment says, without its signs.
fn said(comment: &str) -> String {
    comment.trim().trim_start_matches('#').trim().to_string()
}

/// The targets that can be asked for by name, in order, each once. `listed` ones are commands
/// more likely than files: declared `.PHONY`, or with a name no file has here.
pub fn targets(text: &str) -> Vec<Entry> {
    let mut found: Vec<Entry> = Vec::new();
    let mut phony: Vec<String> = Vec::new();
    let mut comment: Option<String> = None;
    let mut continued = false;
    let mut defining = false;
    for (number, line) in text.lines().enumerate() {
        let goes_on = line.ends_with('\\');
        if std::mem::replace(&mut continued, goes_on) || line.starts_with('\t') {
            comment = None;
            continue;
        }
        let first = line.split_whitespace().next().unwrap_or_default();
        if defining || first == "define" {
            defining = first != "endef";
            comment = None;
            continue;
        }
        if line.starts_with('#') {
            comment = Some(said(line)).filter(|said| !said.is_empty());
            continue;
        }
        let above = comment.take();
        let Some((names, rest)) = rule(line) else {
            continue;
        };
        if names.trim() == ".PHONY" {
            phony.extend(
                rest.trim_end_matches('\\')
                    .split_whitespace()
                    .map(Into::into),
            );
            // Declarations stand between a comment and its rule.
            comment = above;
            continue;
        }
        if sets_variable(rest) {
            continue;
        }
        let beside = line.split_once("##").map(|(_, text)| said(text));
        let about = beside.filter(|text| !text.is_empty()).or(above);
        for name in names.split_whitespace() {
            let special = name.starts_with('.') || name.contains(['%', '$', '(', ')', '*']);
            if special {
                continue;
            }
            match found.iter_mut().find(|entry| entry.name == name) {
                // Another rule of the same target only adds to it.
                Some(entry) => entry.about = entry.about.take().or_else(|| about.clone()),
                None => found.push(Entry {
                    name: name.to_string(),
                    line: number,
                    about: about.clone(),
                    ..Entry::default()
                }),
            }
        }
    }
    for entry in &mut found {
        entry.listed = phony.contains(&entry.name) || !entry.name.contains(['/', '.', '\\']);
    }
    found
}

#[cfg(test)]
#[path = "make_test.rs"]
mod tests;
