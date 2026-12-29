//! Applying a change set as one: every check first, then each change, and when one fails the
//! ones done are taken back. What was done is kept as an [`Undo`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::change::{ChangeSet, Conflict, Operation, Severity, check, edited};

/// The files a change set is applied to: the editor's copy of an open file counts over the one
/// on disk.
pub trait Files {
    /// The file's text; `None` when there is none.
    fn read(&self, path: &Path) -> Option<String>;
    /// Whether there is a file or folder at `path`, one without text too.
    fn exists(&self, path: &Path) -> bool {
        self.read(path).is_some()
    }
    /// Gives the file `text`, making it (and its folders) when missing.
    fn write(&mut self, path: &Path, text: &str) -> Result<()>;
    /// Moves a file, or a folder with everything in it.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<()>;
    fn delete(&mut self, path: &Path) -> Result<()>;
}

/// One thing done, as it can be undone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum Step {
    /// The file had `before` (none: it was made) and now has `after`.
    Write {
        path: PathBuf,
        before: Option<String>,
        after: String,
    },
    Move {
        from: PathBuf,
        to: PathBuf,
    },
    /// The file held `text`.
    Delete {
        path: PathBuf,
        text: String,
    },
}

/// What applying a change set did, to take it back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Undo {
    steps: Vec<Step>,
}

/// What a file was before the changes of an [`Undo`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Before {
    /// It did not exist.
    Missing,
    Text {
        text: String,
    },
    /// Its text is what it is now: it was only moved.
    Same,
}

/// A file's change over a whole [`Undo`]: where it is now, where it was, and what it held.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NetChange {
    pub path: PathBuf,
    pub original: PathBuf,
    pub before: Before,
}

/// Where `path` is once `from` moved to `to`: itself or what is in it.
fn carried(path: &Path, from: &Path, to: &Path) -> Option<PathBuf> {
    let rest = path.strip_prefix(from).ok()?;
    Some(if rest.as_os_str().is_empty() {
        to.to_path_buf()
    } else {
        to.join(rest)
    })
}

/// The files as they were some steps ago.
struct Past<'a> {
    files: &'a dyn Files,
    /// The texts that differ from those of `files`, none where there was no file.
    texts: BTreeMap<PathBuf, Option<String>>,
    /// The moves taken back, `(from, to)` as they were done, the last taken back last.
    moved: Vec<(PathBuf, PathBuf)>,
}

impl Past<'_> {
    /// Where `files` has what was at `path` then; `None` when nothing was there.
    fn now(&self, path: &Path) -> Option<PathBuf> {
        let mut path = path.to_path_buf();
        for (from, to) in self.moved.iter().rev() {
            if let Some(there) = carried(&path, from, to) {
                path = there;
            } else if path.starts_with(to) {
                return None;
            }
        }
        Some(path)
    }

    fn read(&self, path: &Path) -> Option<String> {
        match self.texts.get(path) {
            Some(text) => text.clone(),
            None => self.files.read(&self.now(path)?),
        }
    }

    fn exists(&self, path: &Path) -> bool {
        match self.texts.get(path) {
            Some(text) => text.is_some(),
            None => self.now(path).is_some_and(|now| self.files.exists(&now)),
        }
    }

    fn move_back(&mut self, from: &Path, to: &Path) {
        self.texts = std::mem::take(&mut self.texts)
            .into_iter()
            .map(|(path, text)| (carried(&path, to, from).unwrap_or(path), text))
            .collect();
        self.moved.push((from.to_path_buf(), to.to_path_buf()));
    }
}

impl Undo {
    /// Whether it did nothing.
    pub fn is_empty(&self) -> bool {
        self.steps.is_empty()
    }

    /// The undos one after another, as one: taken back newest first.
    pub fn joined<'a>(undos: impl IntoIterator<Item = &'a Undo>) -> Undo {
        Undo {
            steps: undos
                .into_iter()
                .flat_map(|undo| undo.steps.iter().cloned())
                .collect(),
        }
    }

    /// What something else did to the file at `path`, as if it had been applied: its text
    /// before and after, none where there was no file. `None` when it was not there at all.
    pub fn replaced(path: PathBuf, before: Option<String>, after: Option<String>) -> Option<Undo> {
        let step = match (before, after) {
            (before, Some(after)) => Step::Write {
                path,
                before,
                after,
            },
            (Some(text), None) => Step::Delete { path, text },
            (None, None) => return None,
        };
        Some(Undo { steps: vec![step] })
    }

    /// A change made to the file at `path` by something else, as if it had been applied.
    pub fn rewritten(path: PathBuf, before: String, after: String) -> Undo {
        Undo {
            steps: vec![Step::Write {
                path,
                before: Some(before),
                after,
            }],
        }
    }

    /// Each file's change over all the steps, in the order the files were first touched. A
    /// file made and then deleted is left out.
    pub fn net(&self) -> Vec<NetChange> {
        // Where each touched file is now (none: gone), with where it started and its text then.
        let mut files: Vec<(Option<PathBuf>, PathBuf, Before)> = Vec::new();
        let find = |files: &[(Option<PathBuf>, PathBuf, Before)], path: &Path| {
            files
                .iter()
                .position(|(now, ..)| now.as_deref() == Some(path))
        };
        for step in &self.steps {
            match step {
                Step::Write { path, before, .. } => {
                    if find(&files, path).is_none() {
                        let before = before
                            .as_ref()
                            .map_or(Before::Missing, |text| Before::Text { text: text.clone() });
                        files.push((Some(path.clone()), path.clone(), before));
                    }
                }
                Step::Move { from, to } => {
                    let known = find(&files, from);
                    // What was changed in a folder goes with it.
                    for (now, ..) in &mut files {
                        if let Some(there) = now.as_deref().and_then(|now| carried(now, from, to)) {
                            *now = Some(there);
                        }
                    }
                    if known.is_none() {
                        files.push((Some(to.clone()), from.clone(), Before::Same));
                    }
                }
                Step::Delete { path, text } => match find(&files, path) {
                    Some(at) => files[at].0 = None,
                    None => files.push((None, path.clone(), Before::Text { text: text.clone() })),
                },
            }
        }
        files
            .into_iter()
            .filter(|(now, _, before)| now.is_some() || *before != Before::Missing)
            .map(|(now, original, before)| NetChange {
                path: now.unwrap_or_else(|| original.clone()),
                original,
                before,
            })
            .collect()
    }

    /// The files it touched, where they are now.
    pub fn files(&self) -> Vec<PathBuf> {
        self.steps
            .iter()
            .map(|step| match step {
                Step::Write { path, .. } | Step::Delete { path, .. } => path.clone(),
                Step::Move { to, .. } => to.clone(),
            })
            .collect()
    }

    /// Takes the changes back, newest first, when every file is still as they left it:
    /// `refactor.undo-stale` (`path`) when one changed since.
    pub fn undo(&self, files: &mut dyn Files) -> Result<()> {
        // Each step is checked against the files as the steps after it, taken back first,
        // would leave them: an edited file that was moved since is looked for where it went.
        let mut past = Past {
            files,
            texts: BTreeMap::new(),
            moved: Vec::new(),
        };
        for step in self.steps.iter().rev() {
            let (unchanged, path) = match step {
                Step::Write { path, after, .. } => {
                    (past.read(path).as_deref() == Some(after.as_str()), path)
                }
                Step::Move { from, to } => (past.exists(to) && !past.exists(from), to),
                Step::Delete { path, .. } => (!past.exists(path), path),
            };
            if !unchanged {
                return Err(
                    Error::new("refactor.undo-stale").with("path", path.display().to_string())
                );
            }
            match step {
                Step::Write { path, before, .. } => {
                    past.texts.insert(path.clone(), before.clone());
                }
                Step::Move { from, to } => {
                    past.move_back(from, to);
                }
                Step::Delete { path, text } => {
                    past.texts.insert(path.clone(), Some(text.clone()));
                }
            }
        }
        let reverse: Vec<Step> = self.steps.iter().rev().cloned().collect();
        let mut done = Undo::default();
        for step in &reverse {
            let result = match step {
                Step::Write {
                    path,
                    before: Some(before),
                    after,
                } => files.write(path, before).map(|()| Step::Write {
                    path: path.clone(),
                    before: Some(after.clone()),
                    after: before.clone(),
                }),
                Step::Write {
                    path,
                    before: None,
                    after,
                } => files.delete(path).map(|()| Step::Delete {
                    path: path.clone(),
                    text: after.clone(),
                }),
                Step::Move { from, to } => files.rename(to, from).map(|()| Step::Move {
                    from: to.clone(),
                    to: from.clone(),
                }),
                Step::Delete { path, text } => files.write(path, text).map(|()| Step::Write {
                    path: path.clone(),
                    before: None,
                    after: text.clone(),
                }),
            };
            match result {
                Ok(step) => done.steps.push(step),
                Err(error) => {
                    let _ = done.roll_back(files);
                    return Err(error);
                }
            }
        }
        Ok(())
    }

    /// Takes back what was done so far, after a failure; the first failure of that is kept.
    fn roll_back(&self, files: &mut dyn Files) -> Result<()> {
        let mut first = Ok(());
        for step in self.steps.iter().rev() {
            let result = match step {
                Step::Write {
                    path,
                    before: Some(before),
                    ..
                } => files.write(path, before),
                Step::Write {
                    path, before: None, ..
                } => files.delete(path),
                Step::Move { from, to } => files.rename(to, from),
                Step::Delete { path, text } => files.write(path, text),
            };
            if first.is_ok() {
                first = result;
            }
        }
        first
    }
}

/// Applies `set` to `files` as one. Errors: `refactor.conflicts` (`count`) when it has a
/// conflict of severity error (the language's or [`check`]'s), else the first failure of a
/// change, after the changes done before it were taken back.
pub fn apply(set: &ChangeSet, files: &mut dyn Files) -> Result<Undo> {
    let mut conflicts: Vec<Conflict> = set.conflicts.clone();
    conflicts.extend(check(set, &|path| files.read(path), &|path| {
        files.exists(path)
    }));
    let errors = conflicts
        .iter()
        .filter(|c| c.severity == Severity::Error)
        .count();
    if errors > 0 {
        return Err(Error::new("refactor.conflicts").with("count", errors));
    }
    let mut done = Undo::default();
    for change in &set.changes {
        let path = &change.path;
        let result = match &change.operation {
            Operation::Edit { edits } => {
                let before = files.read(path).unwrap_or_default();
                let after = edited(&before, edits);
                files.write(path, &after).map(|()| Step::Write {
                    path: path.clone(),
                    before: Some(before),
                    after,
                })
            }
            Operation::Create { text } => files.write(path, text).map(|()| Step::Write {
                path: path.clone(),
                before: None,
                after: text.clone(),
            }),
            Operation::Move { to } if to == path => continue,
            Operation::Move { to } => files.rename(path, to).map(|()| Step::Move {
                from: path.clone(),
                to: to.clone(),
            }),
            Operation::Delete => {
                let text = files.read(path).unwrap_or_default();
                files.delete(path).map(|()| Step::Delete {
                    path: path.clone(),
                    text,
                })
            }
        };
        match result {
            Ok(step) => done.steps.push(step),
            Err(error) => {
                let _ = done.roll_back(files);
                return Err(error);
            }
        }
    }
    Ok(done)
}

#[cfg(test)]
#[path = "apply_test.rs"]
mod tests;
