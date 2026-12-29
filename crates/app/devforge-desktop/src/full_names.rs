//! Full names in files no language service changes: a class or package renamed is also named in
//! configurations (`a.b.C` in XML, YAML or properties, `META-INF/services`), in strings, and in
//! code of other languages. A change set tells which names change (`names`, each `{from, to}`);
//! this finds them in the project and adds what follows.
//!
//! Only names with a dot are looked for, and only whole ones: `a.b` is not found in `a.bc`,
//! `x.a.b` or `a.b-c`. In build files a name that is an artifact's rather than a package's (a
//! Maven `groupId`, `a.b:lib`) stays. Text for people (Markdown and the like) changes only when
//! mentions are asked for.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::own_files;

/// Larger files are data, not something that names code.
const MAX_BYTES: u64 = 2 * 1024 * 1024;

/// Files that name code by its full name.
const CODE: &[&str] = &[
    "java",
    "kt",
    "kts",
    "groovy",
    "gradle",
    "scala",
    "xml",
    "properties",
    "yaml",
    "yml",
    "json",
    "toml",
    "conf",
    "cfg",
    "ini",
    "factories",
    "imports",
    "handlers",
    "schemas",
    "html",
    "ftl",
    "ftlh",
    "vm",
    "jsp",
    "jspx",
    "tag",
    "proto",
    "aj",
    "feature",
    "drl",
    "cnf",
    "policy",
];
/// Code in which a class is also written by its simple name.
const SHORT: &[&str] = &["kt", "kts", "groovy", "gradle", "scala"];
/// Text for people.
const PROSE: &[&str] = &["md", "markdown", "mdx", "txt", "adoc", "asciidoc", "rst"];

#[derive(Debug, Clone, Deserialize)]
struct Name {
    from: String,
    to: String,
}

fn part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `text[start..end]` stands as a whole name.
fn whole(text: &str, start: usize, end: usize) -> bool {
    let before = text[..start].chars().next_back();
    let after = text[end..].chars().next();
    !before.is_some_and(|c| part(c) || matches!(c, '.' | '$' | '-'))
        && !after.is_some_and(|c| part(c) || c == '-')
}

/// Whether the name at `start..end` of a build file is an artifact's, not a package's.
fn artifact(text: &str, start: usize, end: usize) -> bool {
    let line_start = text[..start].rfind('\n').map_or(0, |at| at + 1);
    let line_end = text[end..].find('\n').map_or(text.len(), |at| end + at);
    let line = &text[line_start..line_end];
    let rest = text[end..].trim_start_matches(|c: char| part(c) || matches!(c, '.' | '-'));
    rest.starts_with(':')
        || ["groupId", "artifactId", "applicationId"]
            .iter()
            .any(|word| line.contains(word))
        || line.trim_start().starts_with("group")
}

/// Whether the code `text` can mean the class `from` by its simple name.
fn knows(text: &str, from: &str) -> bool {
    let Some((package, _)) = from.rsplit_once('.') else {
        return false;
    };
    text.lines().map(str::trim).any(|line| {
        let line = line.trim_end_matches(';').trim_end();
        let named = line.strip_prefix("import ").map(str::trim);
        named.is_some_and(|name| {
            name == from
                || name
                    .strip_prefix(package)
                    .is_some_and(|rest| matches!(rest, ".*" | "._"))
        }) || line.strip_prefix("package ").map(str::trim) == Some(package)
    })
}

/// Where `names` stand in `text`, each with what replaces it, in order.
fn found(text: &str, names: &[Name], build: bool, short: bool) -> Vec<(usize, usize, String)> {
    let mut all: Vec<(usize, usize, String)> = Vec::new();
    let clear = |all: &[(usize, usize, String)], start: usize, end: usize| {
        !all.iter().any(|(s, e, _)| start < *e && *s < end)
    };
    for name in names {
        for (start, _) in text.match_indices(&name.from) {
            let end = start + name.from.len();
            if whole(text, start, end)
                && !(build && artifact(text, start, end))
                && clear(&all, start, end)
            {
                all.push((start, end, name.to.clone()));
            }
        }
    }
    for name in names.iter().filter(|_| short) {
        let (Some((_, old)), Some((_, new))) =
            (name.from.rsplit_once('.'), name.to.rsplit_once('.'))
        else {
            continue;
        };
        if old == new || !knows(text, &name.from) {
            continue;
        }
        for (start, _) in text.match_indices(old) {
            let end = start + old.len();
            let quoted = text[..start].ends_with(['"', '\'']);
            if whole(text, start, end) && !quoted && clear(&all, start, end) {
                all.push((start, end, new.to_string()));
            }
        }
    }
    all.sort();
    all
}

fn is_build(name: &str) -> bool {
    name == "pom.xml"
        || name.ends_with(".gradle")
        || name.ends_with(".gradle.kts")
        || name.ends_with(".versions.toml")
}

fn in_services(path: &Path) -> bool {
    path.parent().is_some_and(|folder| {
        folder.ends_with("META-INF/services")
            || folder.parent().is_some_and(|f| f.ends_with("META-INF"))
    })
}

/// Adds to the change set `set` what the names it changes (`names`, taken out of it) mean for
/// the other files of the project at `root`; text for people too with `mentions`. `open` gives
/// the text of an open file, `disk` that of any other.
pub fn complete(
    root: &Path,
    set: &mut Value,
    mentions: bool,
    open: &dyn Fn(&Path) -> Option<String>,
    disk: &dyn Fn(&Path) -> Option<String>,
) {
    let names = set.as_object_mut().and_then(|set| set.remove("names"));
    let names: Vec<Name> = names
        .and_then(|names| serde_json::from_value(names).ok())
        .unwrap_or_default();
    let mut names: Vec<Name> = names
        .into_iter()
        .filter(|name| name.from.contains('.') && name.from != name.to)
        .collect();
    if names.is_empty() {
        return;
    }
    // The longest first: `a.b.C$D` before `a.b.C`.
    names.sort_by_key(|name| std::cmp::Reverse(name.from.len()));
    let Some(changes) = set["changes"].as_array_mut() else {
        return;
    };
    let mut edited: HashMap<PathBuf, usize> = HashMap::new();
    let mut moved: Vec<PathBuf> = Vec::new();
    for (at, change) in changes.iter().enumerate() {
        let Some(path) = change["path"].as_str() else {
            continue;
        };
        if change["kind"] == "edit" {
            edited.insert(path.into(), at);
        } else {
            moved.push(path.into());
        }
    }
    let needles = |list: Vec<&str>| {
        let list: Vec<String> = list.into_iter().map(regex::escape).collect();
        regex::bytes::Regex::new(&list.join("|")).ok()
    };
    let full = needles(names.iter().map(|name| name.from.as_str()).collect());
    let simple = needles(
        names
            .iter()
            .filter_map(|name| name.from.rsplit('.').next())
            .collect(),
    );
    let mut files: BTreeMap<PathBuf, (bool, bool)> = BTreeMap::new();
    own_files::walk(
        root,
        |_| true,
        |path, entry| {
            let ending = path.extension().unwrap_or_default().to_string_lossy();
            let ending = ending.to_lowercase();
            let code = CODE.contains(&ending.as_str()) || in_services(&path);
            let prose = mentions && PROSE.contains(&ending.as_str());
            if (code || prose) && entry.metadata().is_ok_and(|about| about.len() <= MAX_BYTES) {
                let short = SHORT.contains(&ending.as_str());
                files.insert(path, (prose, short));
            }
            true
        },
    );
    let mut edits = Vec::new();
    let mut moves = Vec::new();
    for (path, (prose, short)) in files {
        let name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        if in_services(&path)
            && !moved.iter().any(|gone| path.starts_with(gone))
            && let Some((0, end, new)) = found(&name, &names, false, false).into_iter().next()
        {
            let to = path.with_file_name(format!("{new}{}", &name[end..]));
            moves.push(json!({ "path": path, "kind": "move", "to": to }));
        }
        let text = open(&path).or_else(|| {
            // Most files name none of them: their bytes tell without decoding them.
            let bytes = std::fs::read(&path).ok()?;
            let needles = if short { &simple } else { &full };
            let any = needles.as_ref().is_some_and(|n| n.is_match(&bytes));
            if any { disk(&path) } else { None }
        });
        let Some(text) = text else {
            continue;
        };
        let category = if prose { "text" } else { "code" };
        let new: Vec<Value> = found(&text, &names, is_build(&name), short)
            .into_iter()
            .map(|(start, end, new)| {
                json!({ "start": start, "end": end, "old": &text[start..end], "text": new, "category": category })
            })
            .collect();
        if new.is_empty() {
            continue;
        }
        match edited
            .get(&path)
            .and_then(|at| changes[*at]["edits"].as_array_mut())
        {
            // What the language changes itself counts.
            Some(known) => {
                let taken: Vec<(u64, u64)> = known
                    .iter()
                    .filter_map(|e| Some((e["start"].as_u64()?, e["end"].as_u64()?)))
                    .collect();
                known.extend(new.into_iter().filter(|edit| {
                    let (start, end) = (edit["start"].as_u64(), edit["end"].as_u64());
                    !taken
                        .iter()
                        .any(|(s, e)| start < Some(*e) && Some(*s) < end)
                }));
            }
            None => edits.push(json!({ "path": path, "kind": "edit", "edits": new })),
        }
    }
    // Edits are of files where they are now: before any move.
    changes.splice(0..0, edits);
    changes.extend(moves);
}

#[cfg(test)]
#[path = "full_names_test.rs"]
mod tests;
