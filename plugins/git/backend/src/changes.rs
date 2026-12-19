//! A file as it is staged, for the platform's change trackers (the `changeTracker` extension
//! point): the editor marks the lines changed since beside the line numbers, and stages a
//! change by giving the file's text with it put in, which becomes the staged file.

use std::path::Path;

use devforge_base::{Error, Result};
use serde_json::{Value, json};

use crate::blame::repository_of;
use crate::git::Git;

/// The repository holding `path` and the path in it, with `/`.
fn locate(path: &Path) -> Option<(&Path, String)> {
    let root = repository_of(path)?;
    let relative = path.strip_prefix(root).ok()?;
    Some((root, relative.to_string_lossy().replace('\\', "/")))
}

/// The mode and object of `relative` as staged (stage 0); `None` when it is not, or is in
/// conflict.
fn entry(git: &Git, root: &Path, relative: &str) -> Result<Option<(String, String)>> {
    let listed = git.text(root, &["ls-files", "-s", "--", relative], None)?;
    let mut found = None;
    for row in listed.lines() {
        let Some((head, _)) = row.split_once('\t') else {
            continue;
        };
        let mut fields = head.split(' ');
        let (Some(mode), Some(object), Some(stage)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        if stage != "0" {
            return Ok(None);
        }
        found = Some((mode.to_string(), object.to_string()));
    }
    Ok(found)
}

/// `{text}`: the file at `path` as staged; `null` when git does not track it, it is in
/// conflict, or it is not text.
pub fn base(git: &Git, path: &Path) -> Result<Value> {
    let none = json!({ "text": null });
    let Some((root, relative)) = locate(path) else {
        return Ok(none);
    };
    let Some((mode, object)) = entry(git, root, &relative)? else {
        return Ok(none);
    };
    // Links and submodules have no lines.
    if !mode.starts_with("100") {
        return Ok(none);
    }
    let bytes = git.run(root, &["cat-file", "blob", &object], None)?;
    if bytes.contains(&0) {
        return Ok(none);
    }
    Ok(match String::from_utf8(bytes) {
        Ok(text) => json!({ "text": text }),
        Err(_) => none,
    })
}

/// Stages `text` as the file at `path`, keeping its mode; git's filters (line breaks, say)
/// apply to it as to the file itself.
pub fn stage(git: &Git, path: &Path, text: &str) -> Result<Value> {
    let (root, relative) = locate(path).ok_or_else(|| Error::new("git.not-a-repository"))?;
    let (mode, _) = entry(git, root, &relative)?.ok_or_else(|| {
        Error::new("git.failed")
            .with("command", "update-index")
            .with("reason", format!("{relative} is not staged"))
    })?;
    let object = git.text(
        root,
        &["hash-object", "-w", "--stdin", "--path", &relative],
        Some(text.as_bytes()),
    )?;
    let info = format!("{mode},{},{relative}", object.trim());
    git.run(root, &["update-index", "--cacheinfo", &info], None)?;
    Ok(Value::Null)
}

#[cfg(test)]
#[path = "changes_test.rs"]
mod tests;
