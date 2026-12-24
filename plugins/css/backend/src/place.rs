//! What a place in a style sheet is for.

use std::ops::Range;

/// What may be written at a place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    /// A property of a rule; also a nested selector, where a language has them.
    Property,
    /// A value of the property.
    Value(String),
    /// A selector outside of any block.
    Selector,
    /// The rest of an at-rule.
    Rule,
}

/// A place, and the word there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct At {
    pub place: Place,
    /// The word around the offset, with the `@`, `$`, `:` or `--` it starts with.
    pub word: Range<usize>,
}

/// The style sheet in `text` that has `offset`, and whether `//` starts a comment there: all of
/// a style sheet's file, a `<style>` element of a page.
pub fn sheet(extension: &str, text: &str, offset: usize) -> Option<(Range<usize>, bool)> {
    match extension {
        "css" => return Some((0..text.len(), false)),
        "scss" | "less" => return Some((0..text.len(), true)),
        _ => {}
    }
    let open = text.get(..offset)?.rfind("<style")?;
    let start = open + text[open..].find('>')? + 1;
    let end = text[start..]
        .find("</style")
        .map_or(text.len(), |at| start + at);
    let tag = &text[open..start];
    let more = ["scss", "less"].iter().any(|lang| tag.contains(lang));
    (start <= offset && offset <= end).then_some((start..end, more))
}

fn in_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '-' | '_')
}

/// What `offset` of the style sheet `text` is; `None` in comments and strings. `slashes` is
/// whether `//` starts a comment.
pub fn at(text: &str, offset: usize, slashes: bool) -> Option<At> {
    let before = text.get(..offset)?;
    let mut depth = 0usize;
    let mut round = 0usize;
    // Where the statement starts, and its first colon outside of parentheses.
    let (mut start, mut colon) = (0, None);
    let mut rest = before.char_indices().peekable();
    while let Some((i, c)) = rest.next() {
        let next = rest.peek().map(|(_, next)| *next);
        let skip_to = |mark: &str, from: usize| {
            before
                .get(from..)?
                .find(mark)
                .map(|at| from + at + mark.len())
        };
        let after = match (c, next) {
            ('/', Some('*')) => Some(skip_to("*/", i + 2)?),
            ('/', Some('/')) if slashes && !before[..i].ends_with(':') => {
                Some(skip_to("\n", i + 2)?)
            }
            // Interpolation, `#{$name}`.
            ('#' | '@', Some('{')) if slashes => skip_to("}", i + 2),
            ('"' | '\'', _) => {
                let mut end = i + 1;
                loop {
                    let c = before.get(end..)?.chars().next()?;
                    end += c.len_utf8();
                    match c {
                        '\\' => end += before.get(end..)?.chars().next()?.len_utf8(),
                        // One left open ends with its line.
                        '\n' => break,
                        _ if c == before[i..].chars().next()? => break,
                        _ => {}
                    }
                }
                Some(end)
            }
            _ => None,
        };
        if let Some(after) = after {
            while rest.peek().is_some_and(|(at, _)| *at < after) {
                rest.next();
            }
            if before[start..i].trim().is_empty() && c == '/' {
                start = after;
            }
            continue;
        }
        match c {
            '(' => round += 1,
            ')' => round = round.saturating_sub(1),
            '{' | '}' | ';' if round == 0 || c != ';' => {
                match c {
                    '{' => depth += 1,
                    '}' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                (start, colon, round) = (i + 1, None, 0);
            }
            ':' if round == 0 && colon.is_none() => colon = Some(i),
            _ => {}
        }
    }
    let mut from = before
        .char_indices()
        .rev()
        .take_while(|(_, c)| in_word(*c))
        .last()
        .map_or(offset, |(i, _)| i);
    let to = offset
        + text[offset..]
            .find(|c| !in_word(c))
            .unwrap_or(text.len() - offset);
    for sign in ["@", "$", "::", ":"] {
        if text[start..from].ends_with(sign) {
            from -= sign.len();
            break;
        }
    }
    let statement = text[start..from].trim_start();
    let property = colon.map(|at| text[start..at].trim().to_string());
    let place = match property {
        _ if statement.starts_with('@')
            && !text[from..to].starts_with('$')
            && property_is_not_variable(statement) =>
        {
            Place::Rule
        }
        Some(property) if depth > 0 || property.starts_with(['$', '@']) => Place::Value(property),
        _ if depth > 0 => Place::Property,
        _ => Place::Selector,
    };
    Some(At {
        place,
        word: from..to,
    })
}

/// Whether what starts with an `@` is a rule, not a variable of Less (`@gap: 4px`).
fn property_is_not_variable(statement: &str) -> bool {
    let name = statement[1..].trim_start_matches(in_word);
    !name.trim_start().starts_with(':')
}

/// The variables `text` declares: `--name`, `$name` and, with `less`, `@name`.
pub fn variables(text: &str, less: bool) -> Vec<&str> {
    let mut found = Vec::new();
    for (at, _) in text.match_indices(':') {
        let head = text[..at].trim_end();
        let from = head
            .char_indices()
            .rev()
            .take_while(|(_, c)| in_word(*c) || matches!(c, '$' | '@'))
            .last()
            .map_or(head.len(), |(i, _)| i);
        let name = &head[from..];
        let declared =
            name.starts_with("--") || name.starts_with('$') || less && name.starts_with('@');
        if declared && name.len() > 1 && !found.contains(&name) {
            found.push(name);
        }
    }
    found
}

#[cfg(test)]
#[path = "place_test.rs"]
mod tests;
