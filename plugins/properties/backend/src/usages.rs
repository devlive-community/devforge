//! Where code names the keys of translations.

use std::ops::Range;
use std::path::Path;

use serde_json::{Value, json};

use crate::bundles::{Files, place, walk};

const SCRIPTS: [&str; 10] = [
    "js", "jsx", "mjs", "cjs", "ts", "tsx", "mts", "cts", "vue", "svelte",
];
/// The other files looked into.
const CODE: [&str; 13] = [
    "java", "kt", "kts", "groovy", "scala", "html", "htm", "py", "rb", "erb", "php", "go", "rs",
];
/// Larger files are made by programs.
const LARGEST: u64 = 2_000_000;
/// The most places shown.
const MOST: usize = 500;

/// A key named in code: where it is written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub range: Range<usize>,
    /// Surely a key, rather than some text that may be one.
    pub sure: bool,
}

/// What a call that takes a key is named in front of its first argument.
const CALLS: [&str; 5] = [
    "getMessage(",
    "getString(",
    "message(",
    "msg(",
    "translate(",
];
/// Those of scripts, Python, Ruby and PHP besides, and an attribute.
const SHORT_CALLS: [&str; 8] = ["t(", "$t(", "tc(", "$tc(", "te(", "$te(", "__(", "i18nKey="];
/// Those whose argument is a key and nothing else: what is not there is a mistake.
const KEY_CALLS: [&str; 7] = [
    "getMessage(",
    "translate(",
    "t(",
    "$t(",
    "tc(",
    "$tc(",
    "i18nKey=",
];

fn extension(path: &Path) -> &str {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
}

/// Whether `path` is a script of a page, whose translations are JSON or YAML.
pub(crate) fn is_script(path: &Path) -> bool {
    SCRIPTS.contains(&extension(path))
}

/// Whether `text` ends with one of `calls`, not as the end of a longer name.
fn ends_with_call(text: &str, calls: &[&str]) -> bool {
    let text = text.trim_end();
    calls.iter().any(|call| {
        text.strip_suffix(call).is_some_and(|before| {
            !before.ends_with(|c: char| c.is_alphanumeric() || "_$".contains(c))
        })
    })
}

fn is_key(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '-')
}

/// The key written at `offset` of `text`: in a page `#{key}` or `#{key(…)}`, in other code a
/// string, whole or as the `{key}` of a constraint's message.
pub(crate) fn named(path: &Path, text: &str, offset: usize) -> Option<Named> {
    if offset > text.len() || !text.is_char_boundary(offset) {
        return None;
    }
    let line = text[..offset].rfind('\n').map_or(0, |p| p + 1);
    let line_end = text[offset..].find('\n').map_or(text.len(), |p| offset + p);
    let end = offset
        + text[offset..line_end]
            .find(|c| !is_key(c))
            .unwrap_or(line_end - offset);
    let start = text[line..offset].rfind(|c| !is_key(c)).map_or(line, |p| {
        p + line + text[line + p..].chars().next().map_or(1, char::len_utf8)
    });
    let (before, after) = (&text[line..start], &text[end..line_end]);
    let found = |sure: bool| {
        Some(Named {
            range: start..end,
            sure,
        })
    };
    let page = matches!(extension(path), "html" | "htm");
    if page && before.ends_with("#{") {
        return found(true);
    }
    if let Some(before) = before.strip_suffix("\"{") {
        // `@NotNull(message = "{key}")`
        return before.trim_end().ends_with('=').then(|| found(true))?;
    }
    // `namespace:key`
    let before = before
        .strip_suffix(':')
        .map_or(before, |before| before.trim_end_matches(is_key));
    let quote = before.chars().next_back()?;
    let java = matches!(
        extension(path),
        "java" | "kt" | "kts" | "scala" | "go" | "rs"
    );
    if quote != '"' && (java || !matches!(quote, '\'' | '`')) {
        return None;
    }
    let before = &before[..before.len() - 1];
    let closed = after.strip_prefix(quote);
    let sure = ends_with_call(before, &CALLS)
        || (!java && ends_with_call(before, &SHORT_CALLS))
        || closed.is_some_and(|rest| {
            let pipe = rest.trim_start().strip_prefix('|');
            pipe.is_some_and(|rest| rest.trim_start().starts_with("translate"))
        });
    (sure || (!page && closed.is_some())).then(|| found(sure))?
}

/// The keys the code in `text` surely names, whole: not those put together as it runs.
pub(crate) fn keys(path: &Path, text: &str) -> Vec<Range<usize>> {
    let lower = text.to_ascii_lowercase();
    if is_script(path)
        && !["i18n", "transl", "$t("]
            .iter()
            .any(|word| lower.contains(word))
    {
        return Vec::new();
    }
    let mut found: Vec<Range<usize>> = Vec::new();
    for (at, c) in text.char_indices() {
        if !matches!(c, '"' | '\'' | '`' | '{' | ':') {
            continue;
        }
        let Some(Named { range, sure: true }) = named(path, text, at + 1) else {
            continue;
        };
        let key = &text[range.clone()];
        let after = &text[range.end..];
        let line = text[..range.start].rfind('\n').map_or(0, |p| p + 1);
        let before = &text[line..range.start];
        let whole = if before.ends_with('{') {
            // Those of the validation library itself are in the library.
            let library = ["jakarta.", "javax.", "org.hibernate."];
            after.starts_with(['}', '(']) && !library.iter().any(|own| key.starts_with(own))
        } else {
            let quoted = before
                .strip_suffix(':')
                .map_or(before, |before| before.trim_end_matches(is_key));
            let call = quoted
                .get(..quoted.len().saturating_sub(1))
                .unwrap_or_default();
            let mut rest = after.chars();
            rest.next() == quoted.chars().next_back()
                && ends_with_call(call, &KEY_CALLS)
                && !rest.as_str().trim_start().starts_with(['+', '.', '%'])
        };
        let name = key.starts_with(char::is_alphabetic) && !key.ends_with('.');
        if range.start == at + 1 && whole && name && !found.contains(&range) {
            found.push(range);
        }
    }
    found
}

/// Hears of a file, its text and the places in it.
type Found<'a> = dyn FnMut(&Path, &str, Vec<Range<usize>>) + 'a;

/// Where the code of `project` names `key`: a string that is just the key counts when it has a
/// dot, as few other texts are like it.
fn find(project: &Path, key: &str, files: &dyn Files, found: &mut Found<'_>) {
    let mut paths = Vec::new();
    walk(project, &mut |path| {
        let kind = extension(&path);
        let code = SCRIPTS.contains(&kind) || CODE.contains(&kind);
        if code && std::fs::metadata(&path).is_ok_and(|about| about.len() <= LARGEST) {
            paths.push(path);
        }
    });
    paths.sort();
    for path in paths {
        let Some(text) = files.text(&path).filter(|text| text.contains(key)) else {
            continue;
        };
        let places: Vec<Range<usize>> = text
            .match_indices(key)
            .filter_map(|(at, _)| {
                named(&path, &text, at).filter(|n| n.range == (at..at + key.len()))
            })
            .filter(|named| named.sure || key.contains('.'))
            .map(|named| named.range)
            .collect();
        if !places.is_empty() {
            found(&path, &text, places);
        }
    }
}

/// The places that name `key`, for the window.
pub(crate) fn view(project: &Path, key: &str, files: &dyn Files) -> Value {
    let mut all = Vec::new();
    let mut count = 0;
    if !key.is_empty() {
        find(project, key, files, &mut |path, text, places| {
            count += places.len();
            for range in places {
                if all.len() < MOST {
                    let start = text[..range.start].rfind('\n').map_or(0, |p| p + 1);
                    let line = text[start..].lines().next().unwrap_or_default();
                    let shown: String = line.trim().chars().take(200).collect();
                    let file = path.strip_prefix(project).unwrap_or(path);
                    all.push(json!({ "path": path, "file": file, "at": place(text, &range), "text": shown }));
                }
            }
        });
    }
    json!({ "places": all, "count": count })
}

/// The changes that have the code name `to` where it names `key`.
pub(crate) fn renamed(project: &Path, key: &str, to: &str, files: &dyn Files) -> Vec<Value> {
    let mut changes = Vec::new();
    find(project, key, files, &mut |path, _, places| {
        let edits: Vec<Value> = places
            .iter()
            .map(|range| json!({ "start": range.start, "end": range.end, "old": key, "text": to }))
            .collect();
        changes.push(json!({ "path": path, "kind": "edit", "edits": edits }));
    });
    changes
}

#[cfg(test)]
#[path = "usages_test.rs"]
mod tests;
