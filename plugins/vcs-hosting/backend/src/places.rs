//! The files of a repository a build's log names, such as `src/main.rs:12:5`, `src/a.ts(3,9)`,
//! `Foo.java:12` in a stack trace or `File "app/x.py", line 4`. A log has the paths of the
//! machine that built: they are told by their end, among the files Git keeps.

use std::collections::{HashMap, HashSet};

use serde::Serialize;

/// Longer lines are data, not messages.
const MAX_LINE: usize = 4000;

/// A file named in a line: what names it, in UTF-16 columns, and the line of the file, from one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Place {
    pub from: usize,
    pub to: usize,
    /// Its path in the repository, with `/`.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u32>,
}

/// The files of a repository, to find by what a log calls them.
#[derive(Debug)]
pub struct Files<'a> {
    /// The project's name, which is the folder it is built in.
    project: &'a str,
    all: HashSet<&'a str>,
    by_name: HashMap<&'a str, Vec<&'a str>>,
}

fn name_of(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

impl<'a> Files<'a> {
    pub fn new(project: &'a str, paths: impl Iterator<Item = &'a str>) -> Self {
        let mut files = Self {
            project: name_of(project),
            all: HashSet::new(),
            by_name: HashMap::new(),
        };
        for path in paths.filter(|path| !path.is_empty()) {
            files.all.insert(path);
            files.by_name.entry(name_of(path)).or_default().push(path);
        }
        files
    }

    /// The file a log calls `given`; `None` when there is none, or more than one it could be.
    fn find(&self, given: &str) -> Option<&'a str> {
        let given = given.trim_start_matches("./");
        if let Some(path) = self.all.get(given) {
            return Some(path);
        }
        for (at, _) in given.match_indices('/') {
            let rest = &given[at + 1..];
            // A file at the top could be anybody's `README.md`, unless it is in the project.
            let ours = rest.contains('/') || name_of(&given[..at]) == self.project;
            if let Some(path) = self.all.get(rest).filter(|_| ours) {
                return Some(path);
            }
        }
        let end = format!("/{given}");
        let mut like = self
            .by_name
            .get(name_of(given))?
            .iter()
            .filter(|path| path.ends_with(&end));
        match (like.next(), like.next()) {
            (Some(path), None) => Some(path),
            _ => None,
        }
    }

    /// The files named in `text`, in order.
    pub fn places(&self, text: &str) -> Vec<Place> {
        let mut found = Vec::new();
        if text.len() > MAX_LINE {
            return found;
        }
        let mut start = 0;
        while let Some(skipped) = text[start..].find(in_path) {
            let from = start + skipped;
            let length = text[from..].find(|c| !in_path(c));
            let end = length.map_or(text.len(), |length| from + length);
            start = end;
            let word = &text[from..end];
            // `path:12:5`; the colon of a drive (`C:\`) is followed by no number.
            let numbered = word
                .match_indices(':')
                .find(|(at, _)| word[at + 1..].starts_with(|c: char| c.is_ascii_digit()));
            let path = numbered.map_or(word, |(at, _)| &word[..at]);
            let path = path.trim_end_matches(['.', ':']);
            let line = match numbered {
                Some((at, _)) => number(&word[at + 1..]),
                None => ["(", "\", line ", "', line "]
                    .iter()
                    .find_map(|before| number(text[end..].strip_prefix(before)?)),
            };
            let named = path.contains(['/', '\\']) || line.is_some();
            if !named || !name_of(path).contains('.') && !path.contains(['/', '\\']) {
                continue;
            }
            if let Some(path_in) = self.find(&path.replace('\\', "/")) {
                let before = text[..from].encode_utf16().count();
                let shown = if numbered.is_some() {
                    word.trim_end_matches(':')
                } else {
                    path
                };
                found.push(Place {
                    from: before,
                    to: before + shown.encode_utf16().count(),
                    path: path_in.to_string(),
                    line,
                });
            }
        }
        found
    }
}

/// What a path and the numbers after it are made of.
fn in_path(c: char) -> bool {
    c.is_alphanumeric() || "/\\._-+@$~:".contains(c)
}

/// The number `text` starts with, unless it is zero.
fn number(text: &str) -> Option<u32> {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    text[..end].parse().ok().filter(|line| *line > 0)
}

#[cfg(test)]
#[path = "places_test.rs"]
mod tests;
