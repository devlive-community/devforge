//! The change set and the conflicts any change set can have.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What a refactoring changes, in the order it is done: edits first (at the files' paths before
/// any move), then files made, moved and deleted.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChangeSet {
    /// What the refactoring is called, as a message key of whoever made it, with its params.
    pub title: String,
    pub title_params: BTreeMap<String, Value>,
    pub changes: Vec<FileChange>,
    /// What the language found against it.
    pub conflicts: Vec<Conflict>,
}

/// One file's part of a change set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// Names the change for leaving it out; given when missing.
    #[serde(default)]
    pub id: String,
    pub path: PathBuf,
    #[serde(flatten)]
    pub operation: Operation,
}

/// What happens to a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Operation {
    /// Replacements of its text.
    Edit {
        edits: Vec<TextChange>,
    },
    /// A new file with `text`.
    Create {
        text: String,
    },
    /// The file goes to `to`.
    Move {
        to: PathBuf,
    },
    Delete,
}

/// One replacement of a file's text, in bytes of the text before the change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TextChange {
    #[serde(default)]
    pub id: String,
    pub start: usize,
    pub end: usize,
    /// What `start..end` held when the change was worked out; checked before applying.
    #[serde(default)]
    pub old: Option<String>,
    pub text: String,
    /// Where the change is: code, or a mention in a comment, a string or other text, which the
    /// user may well want to leave.
    #[serde(default)]
    pub category: Category,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Category {
    #[default]
    Code,
    Comment,
    String,
    Text,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Severity {
    /// The refactoring cannot be done as it is.
    Error,
    /// It can, but the user should know.
    Warning,
}

/// Something against a change set: a message key (of whoever found it) with its params, and
/// where, if somewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub severity: Severity,
    pub key: String,
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<usize>,
}

impl Conflict {
    pub fn error(key: &str, path: &std::path::Path) -> Self {
        Self {
            severity: Severity::Error,
            key: key.to_string(),
            params: BTreeMap::from([("path".to_string(), Value::from(path.display().to_string()))]),
            path: Some(path.to_path_buf()),
            start: None,
            end: None,
        }
    }

    fn at(mut self, start: usize, end: usize) -> Self {
        self.start = Some(start);
        self.end = Some(end);
        self
    }
}

impl ChangeSet {
    /// Gives every change and edit without an id one: `c<n>` and `c<n>e<m>`.
    pub fn name_changes(&mut self) {
        for (n, change) in self.changes.iter_mut().enumerate() {
            if change.id.is_empty() {
                change.id = format!("c{n}");
            }
            if let Operation::Edit { edits } = &mut change.operation {
                for (m, edit) in edits.iter_mut().enumerate() {
                    if edit.id.is_empty() {
                        edit.id = format!("{}e{m}", change.id);
                    }
                }
            }
        }
    }

    /// The change set without the changes and edits named in `excluded`; a file edit left with
    /// no edits goes too.
    pub fn without(&self, excluded: &BTreeSet<String>) -> ChangeSet {
        let mut kept = self.clone();
        kept.changes.retain_mut(|change| {
            if excluded.contains(&change.id) {
                return false;
            }
            match &mut change.operation {
                Operation::Edit { edits } => {
                    edits.retain(|edit| !excluded.contains(&edit.id));
                    !edits.is_empty()
                }
                _ => true,
            }
        });
        kept
    }
}

/// The conflicts of `set` that are not the language's to find, against the files as they are
/// (`text` reads one; `None` when there is none):
///
/// - `refactor.file-missing`: an edited, moved or deleted file is not there;
/// - `refactor.stale`: an edit's text is no longer what it replaces (the file changed since);
/// - `refactor.overlapping`: two edits of a file overlap, or one lies outside the text;
/// - `refactor.exists`: a file to make, or a move's target, is there already (or is made or
///   moved to twice);
/// - `refactor.edited-deleted`: a file both edited and deleted.
pub fn check(
    set: &ChangeSet,
    text: &dyn Fn(&std::path::Path) -> Option<String>,
    there: &dyn Fn(&std::path::Path) -> bool,
) -> Vec<Conflict> {
    let mut found = Vec::new();
    let mut targets: BTreeSet<PathBuf> = BTreeSet::new();
    let mut deleted: BTreeSet<&PathBuf> = BTreeSet::new();
    let mut edited: BTreeSet<&PathBuf> = BTreeSet::new();
    let mut texts: BTreeMap<PathBuf, Option<String>> = BTreeMap::new();
    let mut read = |path: &PathBuf| -> Option<String> {
        texts
            .entry(path.clone())
            .or_insert_with(|| text(path))
            .clone()
    };
    for change in &set.changes {
        let path = &change.path;
        match &change.operation {
            Operation::Edit { edits } => {
                edited.insert(path);
                let Some(current) = read(path) else {
                    found.push(Conflict::error("refactor.file-missing", path));
                    continue;
                };
                let mut ranges: Vec<(usize, usize)> =
                    edits.iter().map(|e| (e.start, e.end)).collect();
                ranges.sort_unstable();
                let outside = edits.iter().find(|e| {
                    e.start > e.end
                        || e.end > current.len()
                        || !current.is_char_boundary(e.start)
                        || !current.is_char_boundary(e.end)
                });
                if let Some(edit) = outside {
                    found.push(
                        Conflict::error("refactor.overlapping", path).at(edit.start, edit.end),
                    );
                    continue;
                }
                if let Some(pair) = ranges
                    .windows(2)
                    .find(|w| w[1].0 < w[0].1 || (w[0] == w[1] && w[0].0 != w[0].1))
                {
                    found.push(
                        Conflict::error("refactor.overlapping", path).at(pair[1].0, pair[1].1),
                    );
                    continue;
                }
                if let Some(edit) = edits.iter().find(|e| {
                    e.old
                        .as_deref()
                        .is_some_and(|old| current[e.start..e.end] != *old)
                }) {
                    found.push(Conflict::error("refactor.stale", path).at(edit.start, edit.end));
                }
            }
            Operation::Create { .. } => {
                if there(path) || !targets.insert(path.clone()) {
                    found.push(Conflict::error("refactor.exists", path));
                }
            }
            Operation::Move { to } => {
                if !there(path) {
                    found.push(Conflict::error("refactor.file-missing", path));
                }
                let taken = to != path && there(to);
                if taken || !targets.insert(to.clone()) {
                    found.push(Conflict::error("refactor.exists", to));
                }
            }
            Operation::Delete => {
                if !there(path) {
                    found.push(Conflict::error("refactor.file-missing", path));
                }
                deleted.insert(path);
            }
        }
    }
    for path in edited.intersection(&deleted) {
        found.push(Conflict::error("refactor.edited-deleted", path));
    }
    found
}

/// `text` with `edits` applied (checked before: inside the text, not overlapping).
pub(crate) fn edited(text: &str, edits: &[TextChange]) -> String {
    let mut sorted: Vec<&TextChange> = edits.iter().collect();
    sorted.sort_by_key(|e| (e.start, e.end));
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for edit in sorted {
        out.push_str(&text[at..edit.start]);
        out.push_str(&edit.text);
        at = edit.end;
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
#[path = "change_test.rs"]
mod tests;
