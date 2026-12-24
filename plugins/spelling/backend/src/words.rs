//! The English words of a file that are meant to be read: those of its comments, or of its
//! whole text when it is prose. Names of code, addresses and the like are left out.

use std::collections::HashSet;
use std::ops::Range;
use std::path::Path;

/// The least letters of a word that is looked up; shorter ones are mostly abbreviations.
const LEAST: usize = 4;

/// How a kind of file marks comments.
struct Syntax {
    line: &'static [&'static str],
    block: &'static [(&'static str, &'static str)],
    quotes: &'static [char],
}

const C: Syntax = Syntax {
    line: &["//"],
    block: &[("/*", "*/")],
    quotes: &['"', '\'', '`'],
};
/// Lifetimes are written with a quote.
const RUST: Syntax = Syntax {
    quotes: &['"'],
    ..C
};
const CSS: Syntax = Syntax { line: &[], ..C };
const HASH: Syntax = Syntax {
    line: &["#"],
    block: &[],
    quotes: &['"', '\''],
};
/// A quote is a character like any other.
const PROPERTIES: Syntax = Syntax {
    quotes: &[],
    ..HASH
};
const SQL: Syntax = Syntax {
    line: &["--"],
    block: &[("/*", "*/")],
    quotes: &['"', '\'', '`'],
};
const MARKUP: Syntax = Syntax {
    line: &[],
    block: &[("<!--", "-->")],
    quotes: &[],
};

/// The syntax of the file at `path`; `None` when all of it is prose.
fn syntax(path: &Path) -> Option<&'static Syntax> {
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    Some(match extension.as_str() {
        "md" | "markdown" | "txt" => return None,
        "rs" => &RUST,
        "css" => &CSS,
        "yml" | "yaml" | "toml" | "sh" | "py" | "rb" => &HASH,
        "properties" => &PROPERTIES,
        "sql" => &SQL,
        "xml" | "html" | "svg" | "vue" => &MARKUP,
        _ => &C,
    })
}

/// Where the comments of `text` are.
fn comments(text: &str, syntax: &Syntax) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(c) = text[at..].chars().next() {
        let rest = &text[at..];
        let block = syntax.block.iter().find(|(open, _)| rest.starts_with(open));
        let end = if let Some((open, close)) = block {
            let end = rest[open.len()..]
                .find(close)
                .map_or(text.len(), |n| at + open.len() + n + close.len());
            found.push(at..end);
            end
        } else if syntax.line.iter().any(|mark| rest.starts_with(mark))
            // `a#b` and `$#` are no comments.
            && (c != '#' || text[..at].chars().next_back().is_none_or(char::is_whitespace))
        {
            let end = rest.find('\n').map_or(text.len(), |n| at + n);
            found.push(at..end);
            end
        } else if syntax.quotes.contains(&c) {
            at + string_length(rest, c)
        } else {
            at + c.len_utf8()
        };
        at = end;
    }
    found
}

/// How long the string `rest` begins with is; one never closed ends with its line.
fn string_length(rest: &str, quote: char) -> usize {
    let triple: String = std::iter::repeat_n(quote, 3).collect();
    if quote != '`' && rest.starts_with(&triple) {
        return rest[3..].find(&triple).map_or(rest.len(), |n| n + 6);
    }
    let mut escaped = false;
    for (n, c) in rest.char_indices().skip(1) {
        match c {
            '\n' if quote != '`' => return n,
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            c if c == quote => return n + c.len_utf8(),
            _ => {}
        }
    }
    rest.len()
}

/// Puts spaces where `text` names code instead of saying something: what is in backticks,
/// `{@code …}`, tags, fenced blocks, and the names after `@param`. Lengths stay.
fn prose(text: &str, markdown: bool) -> String {
    let mut out = text.as_bytes().to_vec();
    let mut hide = |range: Range<usize>| {
        for byte in &mut out[range] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    };
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        let line = rest.find('\n').unwrap_or(rest.len());
        let line_start = text[..at].rfind('\n').map_or(0, |n| n + 1);
        let length =
            if markdown && rest.starts_with("```") && text[line_start..at].trim().is_empty() {
                rest[3..].find("\n```").map_or(rest.len(), |n| n + 7)
            } else if rest.starts_with('`') {
                let marks = rest.len() - rest.trim_start_matches('`').len();
                rest[marks..line.max(marks)]
                    .find(&rest[..marks])
                    .map_or(marks, |n| n + 2 * marks)
            } else if rest.starts_with("{@") {
                rest.find('}').map_or(line, |n| n + 1)
            } else if rest.starts_with('<')
                && rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/')
            {
                rest[..line].find('>').map_or(1, |n| n + 1)
            } else if let Some(tagged) = rest.strip_prefix('@') {
                let tag = tagged
                    .find(|c: char| !c.is_ascii_alphanumeric())
                    .map_or(rest.len(), |n| n + 1);
                if matches!(
                    &rest[1..tag],
                    "param" | "throws" | "exception" | "see" | "author" | "template"
                ) {
                    let name = &rest[tag..line.max(tag)];
                    let start = name.len() - name.trim_start().len();
                    let whole = matches!(&rest[1..tag], "see" | "author");
                    let end = name[start..]
                        .find(char::is_whitespace)
                        .filter(|_| !whole)
                        .map_or(name.len(), |n| start + n);
                    tag + end
                } else {
                    tag
                }
            } else {
                at += rest.chars().next().map_or(1, char::len_utf8);
                continue;
            };
        hide(at..at + length);
        at += length;
    }
    // Only whole characters were replaced.
    String::from_utf8(out).unwrap_or_default()
}

/// The words in `text`, each part of a compound one its own, with where they are.
fn spoken(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut at = 0;
    for token in text.split(char::is_whitespace) {
        let start = at;
        at += token.len();
        at += text[at..].chars().next().map_or(0, char::len_utf8);
        let letter = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$' | '/' | '\\');
        let trimmed = token.trim_start_matches(|c| !letter(c));
        let start = start + token.len() - trimmed.len();
        let word = trimmed.trim_end_matches(|c| !letter(c));
        let plain = |c: char| c.is_ascii_alphabetic() || matches!(c, '\'' | '’' | '-');
        if !word.chars().all(plain) {
            continue;
        }
        let mut offset = start;
        for part in word.split('-') {
            let bare = part
                .strip_suffix("'s")
                .or_else(|| part.strip_suffix("’s"))
                .unwrap_or(part)
                .trim_matches(['\'', '’']);
            let lead = part.find(bare).unwrap_or(0);
            // Capitals after the first letter are of names and abbreviations.
            if bare.len() >= LEAST && !bare.chars().skip(1).any(char::is_uppercase) {
                found.push(offset + lead..offset + lead + bare.len());
            }
            offset += part.len() + 1;
        }
    }
    found
}

/// The names in `code` and the words they are made of, in lower case.
fn names(code: &str, into: &mut HashSet<String>) {
    for name in code.split(|c: char| !c.is_ascii_alphabetic()) {
        if name.len() < LEAST {
            continue;
        }
        into.insert(name.to_lowercase());
        let mut start = 0;
        for (n, c) in name.char_indices().skip(1) {
            if c.is_uppercase() {
                into.insert(name[start..n].to_lowercase());
                start = n;
            }
        }
        into.insert(name[start..].to_lowercase());
    }
}

/// The words of the file at `path` that may be misspelled: `known` says which are right, in
/// lower case. A word its code uses as a name is taken for right.
pub fn misspelled(path: &Path, text: &str, known: &dyn Fn(&str) -> bool) -> Vec<Range<usize>> {
    let syntax = syntax(path);
    let places = syntax.map_or_else(
        || std::iter::once(0..text.len()).collect(),
        |s| comments(text, s),
    );
    let mut named = HashSet::new();
    if syntax.is_some() {
        let mut from = 0;
        for comment in &places {
            names(&text[from..comment.start], &mut named);
            from = comment.end;
        }
        names(&text[from..], &mut named);
    }
    places
        .into_iter()
        .flat_map(|place| {
            let shown = prose(&text[place.clone()], syntax.is_none());
            spoken(&shown)
                .into_iter()
                .map(move |word| place.start + word.start..place.start + word.end)
        })
        .filter(|word| {
            let word = text[word.clone()].to_lowercase().replace('’', "'");
            !named.contains(&word) && !known(&word)
        })
        .collect()
}

#[cfg(test)]
#[path = "words_test.rs"]
mod tests;
