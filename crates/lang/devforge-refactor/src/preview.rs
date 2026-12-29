//! What the preview shows of a change set: each file with its operation and, for edits, each
//! edit's line before and after, and the whole text before and after for a comparison.

use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::change::{Category, ChangeSet, Conflict, Operation, check, edited};

/// A change set as the preview shows it, with every conflict found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub files: Vec<FilePreview>,
    pub conflicts: Vec<Conflict>,
}

/// One file's change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FilePreview {
    pub id: String,
    pub path: PathBuf,
    /// `edit`, `create`, `move` or `delete`.
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<PathBuf>,
    pub edits: Vec<EditPreview>,
    /// The text before (none for a file made) and after (none for one deleted).
    pub before: Option<String>,
    pub after: Option<String>,
}

/// One edit: its line (from 0) and that line before and after it, the changed part marked by
/// character offsets in each.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditPreview {
    pub id: String,
    pub line: usize,
    pub category: Category,
    pub before: String,
    pub after: String,
    /// The changed characters of `before` and of `after`, `[from, to)` in UTF-16 units.
    pub removed: (usize, usize),
    pub added: (usize, usize),
}

fn utf16(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The preview of `set` against the files as they are (`text` reads one, `there` tells whether
/// there is one), its conflicts the
/// language's and those of [`check`].
pub fn preview(
    set: &ChangeSet,
    text: &dyn Fn(&Path) -> Option<String>,
    there: &dyn Fn(&Path) -> bool,
) -> Preview {
    let mut conflicts = set.conflicts.clone();
    let mine = check(set, text, there);
    conflicts.extend(mine.iter().cloned());
    let broken = |path: &Path| mine.iter().any(|c| c.path.as_deref() == Some(path));
    let files = set
        .changes
        .iter()
        .map(|change| {
            let current = text(&change.path);
            let mut file = FilePreview {
                id: change.id.clone(),
                path: change.path.clone(),
                kind: "edit",
                to: None,
                edits: Vec::new(),
                before: current.clone(),
                after: current.clone(),
            };
            match &change.operation {
                Operation::Edit { edits } => {
                    if let (Some(current), false) = (current.as_deref(), broken(&change.path)) {
                        file.after = Some(edited(current, edits));
                        let mut sorted: Vec<_> = edits.iter().collect();
                        sorted.sort_by_key(|e| e.start);
                        file.edits = sorted
                            .into_iter()
                            .map(|edit| {
                                let line_start =
                                    current[..edit.start].rfind('\n').map_or(0, |p| p + 1);
                                let line_end = current[edit.end..]
                                    .find('\n')
                                    .map_or(current.len(), |p| edit.end + p);
                                let head = &current[line_start..edit.start];
                                let tail = &current[edit.end..line_end];
                                let from = utf16(head);
                                EditPreview {
                                    id: edit.id.clone(),
                                    line: current[..edit.start].matches('\n').count(),
                                    category: edit.category,
                                    before: current[line_start..line_end].to_string(),
                                    after: format!("{head}{}{tail}", edit.text),
                                    removed: (from, from + utf16(&current[edit.start..edit.end])),
                                    added: (from, from + utf16(&edit.text)),
                                }
                            })
                            .collect();
                    }
                }
                Operation::Create { text } => {
                    file.kind = "create";
                    file.before = None;
                    file.after = Some(text.clone());
                }
                Operation::Move { to } => {
                    file.kind = "move";
                    file.to = Some(to.clone());
                }
                Operation::Delete => {
                    file.kind = "delete";
                    file.after = None;
                }
            }
            file
        })
        .collect();
    Preview { files, conflicts }
}

#[cfg(test)]
#[path = "preview_test.rs"]
mod tests;
