//! Translations in YAML: maps in block style with texts on one line, in quotes, or as blocks.
//! Whatever else a file holds is left alone.

use super::{Item, Place, indent, line_start, newline, unit};

/// Where the key ends that `line` starts with, and what it is; its colon follows.
fn key_of(line: &str) -> Option<(usize, String)> {
    let end = match line.chars().next()? {
        quote @ ('"' | '\'') => {
            let mut chars = line.char_indices().skip(1);
            loop {
                match chars.next()? {
                    (_, '\\') if quote == '"' => drop(chars.next()),
                    (at, c) if c == quote => break at + 1,
                    _ => {}
                }
            }
        }
        '-' if line[1..].starts_with([' ', '\r']) || line.len() == 1 => return None,
        '[' | '{' | '&' | '*' | '!' | '|' | '>' | '%' | '@' | '`' | '?' => return None,
        _ => line
            .match_indices(':')
            .map(|(at, _)| at)
            .find(|at| line[at + 1..].is_empty() || line[at + 1..].starts_with([' ', '\t']))?,
    };
    let after = line[end..].trim_start();
    after
        .strip_prefix(':')
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
        .then(|| (end, unquoted(line[..end].trim_end())))
}

fn unquoted(text: &str) -> String {
    if text.len() >= 2 && text.starts_with('"') && text.ends_with('"') {
        let known = serde_json::from_str(text).ok();
        return known.unwrap_or_else(|| text[1..text.len() - 1].to_string());
    }
    if text.len() >= 2 && text.starts_with('\'') && text.ends_with('\'') {
        return text[1..text.len() - 1].replace("''", "'");
    }
    text.to_string()
}

/// `text` up to a comment.
fn without_comment(text: &str) -> &str {
    let end = match text.chars().next() {
        Some('"') => {
            let mut before = false;
            text.char_indices().skip(1).find_map(|(at, c)| {
                let ends = c == '"' && !before;
                before = c == '\\' && !before;
                ends.then_some(at + 1)
            })
        }
        Some('\'') => {
            let mut at = 1;
            loop {
                match text[at..].find('\'') {
                    Some(p) if text[at + p + 1..].starts_with('\'') => at += p + 2,
                    Some(p) => break Some(at + p + 1),
                    None => break None,
                }
            }
        }
        Some('#') => Some(0),
        _ => text.find(" #"),
    };
    text[..end.unwrap_or(text.len())].trim_end()
}

struct Line<'a> {
    start: usize,
    indent: usize,
    /// Without its indentation and end.
    text: &'a str,
}

impl Line<'_> {
    fn blank(&self) -> bool {
        self.text.is_empty()
    }

    fn end(&self) -> usize {
        self.start + self.indent + self.text.len()
    }
}

fn lines(text: &str) -> Vec<Line<'_>> {
    let mut start = 0;
    text.split_inclusive('\n')
        .map(|whole| {
            let own = whole.trim_end();
            let indent = own.len() - own.trim_start_matches(' ').len();
            let line = Line {
                start,
                indent,
                text: &own[indent..],
            };
            start += whole.len();
            line
        })
        .collect()
}

pub(super) fn items(text: &str) -> Vec<Item> {
    let lines = lines(text);
    let mut items: Vec<Item> = Vec::new();
    // The maps around: their indentation and item.
    let mut around: Vec<(usize, usize)> = Vec::new();
    let mut at = 0;
    while at < lines.len() {
        let line = &lines[at];
        at += 1;
        if line.blank() || line.text.starts_with('#') || line.text.starts_with("---") {
            continue;
        }
        let Some((end, name)) = key_of(line.text) else {
            continue;
        };
        while around
            .last()
            .is_some_and(|(indent, _)| *indent >= line.indent)
        {
            around.pop();
        }
        let start = line.start + line.indent;
        let colon = start + end + line.text[end..].find(':').unwrap_or(0) + 1;
        let rest = &text[colon..line.end()];
        let value = without_comment(rest.trim_start());
        let from = if value.is_empty() {
            colon
        } else {
            colon + rest.len() - rest.trim_start().len()
        };
        // What belongs to it: the lines further in.
        let first = at;
        let mut last = at;
        for (index, inner) in lines.iter().enumerate().skip(at) {
            let list = inner.indent == line.indent && inner.text.starts_with("- ");
            if inner.blank() {
                continue;
            }
            if inner.indent <= line.indent && !list {
                break;
            }
            last = index + 1;
        }
        let inside = &lines[first..last];
        let mut path = around
            .last()
            .map_or_else(Vec::new, |(_, item)| items[*item].path.clone());
        path.push(name);
        let mut item = Item {
            path,
            key: start..start + end,
            value: from..from + value.len(),
            text: None,
            map: false,
        };
        let code = |inner: &&Line<'_>| !inner.blank() && !inner.text.starts_with('#');
        match value.chars().next() {
            None => match inside.iter().find(code) {
                None => item.text = Some(String::new()),
                Some(inner) if key_of(inner.text).is_some() => {
                    item.map = true;
                    item.value = lines[first].start..inside.last().map_or(from, Line::end);
                    around.push((line.indent, items.len()));
                }
                // A list, or a text that starts on the next line.
                Some(_) => {
                    item.value.end = inside.last().map_or(from, Line::end);
                    at = last;
                }
            },
            Some(style @ ('|' | '>')) => {
                let deep = inside.iter().find(|inner| !inner.blank());
                let deep = deep.map_or(0, |inner| inner.indent);
                let texts: Vec<String> = inside
                    .iter()
                    .map(|inner| {
                        let more = inner.indent.saturating_sub(deep);
                        format!("{}{}", " ".repeat(more), inner.text)
                    })
                    .collect();
                item.text = Some(texts.join(if style == '|' { "\n" } else { " " }));
                item.value.end = inside.last().map_or(item.value.end, Line::end);
                at = last;
            }
            Some('[' | '{' | '&' | '*' | '!') => {
                item.value.end = inside.last().map_or(item.value.end, Line::end);
                at = last;
            }
            Some(_) if inside.iter().any(|inner| code(&inner)) => {
                // It goes on in the next lines.
                item.value.end = inside.last().map_or(item.value.end, Line::end);
                let whole = &text[item.value.clone()];
                let joined = whole.split('\n').map(str::trim).collect::<Vec<_>>();
                item.text = Some(unquoted(&joined.join(" ")));
                at = last;
            }
            Some(_) => item.text = Some(unquoted(value)),
        }
        items.push(item);
    }
    items
}

/// Whether `text` can stand without quotes and stays the same text.
fn plain(text: &str) -> bool {
    let first = text.chars().next().is_some_and(char::is_alphabetic);
    let word = text.to_ascii_lowercase();
    let known = ["true", "false", "yes", "no", "on", "off", "null", "y", "n"];
    first
        && !known.contains(&word.as_str())
        && !text.contains(['\n', '\t', '\r'])
        && !text.contains(": ")
        && !text.contains(" #")
        && !text.ends_with([':', ' '])
}

fn double(text: &str) -> String {
    super::json::quoted(text)
}

/// `value` as it is written in place of `before`; `alone`: after a colon with nothing behind it.
pub(super) fn scalar(value: &str, before: &str, alone: bool) -> String {
    let written = if before.starts_with('"') {
        double(value)
    } else if before.starts_with('\'') && !value.contains(['\n', '\r']) {
        format!("'{}'", value.replace('\'', "''"))
    } else if plain(value) {
        value.to_string()
    } else {
        double(value)
    };
    if alone {
        format!(" {written}")
    } else {
        written
    }
}

pub(super) fn key(name: &str) -> String {
    if plain(name) && !name.contains(':') {
        name.to_string()
    } else {
        double(name)
    }
}

pub(super) fn insert(
    text: &str,
    items: &[Item],
    place: &Place<'_>,
    steps: &[&str],
    value: &str,
) -> String {
    let (line, unit) = (newline(text), unit(text, items));
    // Texts beside it show whether they are in quotes.
    let quote = items.iter().filter(|item| item.text.is_some());
    let quote = quote
        .map(|item| &text[item.value.clone()])
        .find(|value| !value.is_empty());
    let mut indent = match place {
        Place::After(item) | Place::Before(item) => indent(text, item.key.start).to_string(),
        Place::Alone(Some(item)) => format!("{}{unit}", indent(text, item.key.start)),
        Place::Alone(None) => String::new(),
    };
    let mut new = String::new();
    for (index, step) in steps.iter().enumerate() {
        if index > 0 {
            new.push_str(line);
            indent.push_str(&unit);
        }
        new.push_str(&format!("{indent}{}:", key(step)));
    }
    let written = scalar(value, quote.unwrap_or_default(), true);
    new.push_str(&written);
    let mut out = text.to_string();
    let end_of_line = |at: usize| text[at..].find('\n').map_or(text.len(), |p| at + p);
    let at = match place {
        Place::Before(item) => {
            out.insert_str(line_start(text, item.key.start), &format!("{new}{line}"));
            return out;
        }
        Place::After(item) => end_of_line(item.value.end),
        Place::Alone(Some(item)) => end_of_line(item.key.end),
        Place::Alone(None) => text.trim_end().len(),
    };
    let at = if text[..at].ends_with('\r') {
        at - 1
    } else {
        at
    };
    let lead = if at == 0 { "" } else { line };
    let end = if text[at..].is_empty() { line } else { "" };
    out.insert_str(at, &format!("{lead}{new}{end}"));
    out
}

pub(super) fn remove(text: &str, items: &[Item], path: &[String]) -> String {
    let mut out = text.to_string();
    if let Some(item) = items.iter().find(|item| item.path == path) {
        let end = item.value.end.max(item.key.end);
        let end = text[end..].find('\n').map_or(text.len(), |p| end + p + 1);
        out.replace_range(line_start(text, item.key.start)..end, "");
    }
    out
}
