//! Translations in JSON.

use std::ops::Range;

use super::{Item, Place, Refused, indent, newline, unit};

/// How deep maps may be in each other.
const DEEPEST: usize = 100;

struct Scanner<'a> {
    text: &'a str,
    at: usize,
    items: Vec<Item>,
}

pub(super) fn items(text: &str) -> Result<Vec<Item>, Refused> {
    let mut scanner = Scanner {
        text,
        at: 0,
        items: Vec::new(),
    };
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    if scanner.next() != Some(b'{') {
        return Err(Refused::Broken);
    }
    scanner.map(&mut Vec::new()).ok_or(Refused::Broken)?;
    match scanner.next() {
        None => Ok(scanner.items),
        Some(_) => Err(Refused::Broken),
    }
}

impl Scanner<'_> {
    /// The next byte that is no white space; it stays the next.
    fn next(&mut self) -> Option<u8> {
        let rest = &self.text.as_bytes()[self.at..];
        let blank = rest
            .iter()
            .take_while(|b| b" \t\r\n\xef\xbb\xbf".contains(b));
        self.at += blank.count();
        self.text.as_bytes().get(self.at).copied()
    }

    fn take(&mut self, wanted: u8) -> Option<()> {
        (self.next()? == wanted).then(|| self.at += 1)
    }

    /// The string that starts here.
    fn string(&mut self) -> Option<(Range<usize>, String)> {
        self.take(b'"')?;
        let start = self.at - 1;
        loop {
            match self.text.as_bytes().get(self.at)? {
                b'\\' => self.at += 2,
                b'"' => break,
                _ => self.at += 1,
            }
        }
        self.at += 1;
        let range = start..self.at;
        let value = serde_json::from_str(self.text.get(range.clone())?).ok()?;
        Some((range, value))
    }

    fn map(&mut self, path: &mut Vec<String>) -> Option<()> {
        self.take(b'{')?;
        if path.len() > DEEPEST {
            return None;
        }
        if self.next()? == b'}' {
            return self.take(b'}');
        }
        loop {
            self.next();
            let (key, name) = self.string()?;
            self.take(b':')?;
            let first = self.next()?;
            let start = self.at;
            path.push(name);
            // Before what is in it.
            let own = self.items.len();
            self.items.push(Item {
                path: path.clone(),
                key,
                value: start..start,
                text: None,
                map: first == b'{',
            });
            match first {
                b'"' => self.items[own].text = Some(self.string()?.1),
                b'{' => self.map(path)?,
                b'[' => self.list()?,
                _ => self.word()?,
            }
            self.items[own].value.end = self.at;
            path.pop();
            match self.next()? {
                b',' => self.at += 1,
                b'}' => return self.take(b'}'),
                _ => return None,
            }
        }
    }

    /// Passes over a list, whatever is in it.
    fn list(&mut self) -> Option<()> {
        let mut open = 0;
        loop {
            match self.next()? {
                b'"' => {
                    self.string()?;
                    continue;
                }
                b'[' | b'{' => open += 1,
                b']' | b'}' => open -= 1,
                _ => {}
            }
            self.at += 1;
            if open == 0 {
                return Some(());
            }
        }
    }

    /// Passes over a number, `true`, `false` or `null`.
    fn word(&mut self) -> Option<()> {
        let rest = &self.text[self.at..];
        let end = rest.find(|c: char| !c.is_ascii_alphanumeric() && !"+-.".contains(c));
        let end = end.unwrap_or(rest.len());
        self.at += end;
        (end > 0).then_some(())
    }
}

pub(super) fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

/// `value` under `steps`, one line for each where `line` breaks lines.
fn member(steps: &[&str], value: &str, line: &str, indent: &str, unit: &str) -> String {
    let key = quoted(steps[0]);
    if steps.len() == 1 {
        return format!("{key}: {}", quoted(value));
    }
    let inner = if line.is_empty() {
        String::new()
    } else {
        format!("{indent}{unit}")
    };
    let rest = member(&steps[1..], value, line, &inner, unit);
    format!("{key}: {{{line}{inner}{rest}{line}{indent}}}")
}

pub(super) fn insert(
    text: &str,
    items: &[Item],
    place: &Place<'_>,
    steps: &[&str],
    value: &str,
) -> String {
    let unit = unit(text, items);
    let mut out = text.to_string();
    match place {
        Place::After(item) | Place::Before(item) => {
            // Whether each has its own line, as in all but files on one line.
            let start = super::line_start(text, item.key.start);
            let own = text[start..item.key.start].trim().is_empty() && text.contains('\n');
            let (line, indent) = if own {
                (newline(text), indent(text, item.key.start))
            } else {
                ("", "")
            };
            let new = member(steps, value, line, indent, &unit);
            let gap = if own {
                format!("{line}{indent}")
            } else {
                " ".to_string()
            };
            if matches!(place, Place::After(_)) {
                out.insert_str(item.value.end, &format!(",{gap}{new}"));
            } else {
                out.insert_str(item.key.start, &format!("{new},{gap}"));
            }
        }
        Place::Alone(within) => {
            let line = newline(text);
            let outer = within.map_or("", |item| indent(text, item.key.start));
            let inner = format!("{outer}{unit}");
            let new = member(steps, value, line, &inner, &unit);
            let new = format!("{{{line}{inner}{new}{line}{outer}}}");
            let range = within.map_or_else(
                || {
                    let start = text.find('{').unwrap_or(0);
                    start..text.rfind('}').map_or(text.len(), |at| at + 1)
                },
                |item| item.value.clone(),
            );
            let end = if text.trim().is_empty() { line } else { "" };
            out.replace_range(range, &format!("{new}{end}"));
        }
    }
    out
}

pub(super) fn remove(text: &str, items: &[Item], path: &[String]) -> String {
    let mut out = text.to_string();
    let siblings: Vec<&Item> = items
        .iter()
        .filter(|item| item.parent() == &path[..path.len() - 1])
        .collect();
    let Some(at) = siblings.iter().position(|item| item.path == path) else {
        return out;
    };
    let own = siblings[at];
    let range = match (siblings.get(at + 1), at.checked_sub(1)) {
        (Some(next), _) => own.key.start..next.key.start,
        (None, Some(before)) => siblings[before].value.end..own.value.end,
        // The only one in the file.
        (None, None) => {
            let open = text[..own.key.start].rfind('{').map_or(0, |p| p + 1);
            let close = text[own.value.end..].find('}');
            open..close.map_or(text.len(), |p| own.value.end + p)
        }
    };
    out.replace_range(range, "");
    out
}
