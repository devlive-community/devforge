//! Whether a project has files a plugin cares about, by their names.

use std::collections::VecDeque;
use std::path::Path;

use crate::roots::{MAX_FOLDERS, SKIPPED};

/// Whether the file called `name` is one `pattern` means: a whole name (`go.mod`), or an ending
/// after a star (`*.go`).
fn fits(pattern: &str, name: &str) -> bool {
    match pattern.strip_prefix('*') {
        Some(ending) => name.len() > ending.len() && name.ends_with(ending),
        None => name == pattern,
    }
}

/// For each list of `wanted` patterns, how many folders deep the nearest file of `project` is that
/// one of them means; none when it has none. Hidden folders, dependencies and build output are not looked in, and links are not followed.
pub fn matching(project: &Path, wanted: &[Vec<String>]) -> Vec<Option<usize>> {
    let mut found: Vec<Option<usize>> = vec![None; wanted.len()];
    let mut pending = VecDeque::from([(project.to_path_buf(), 0)]);
    let mut looked = 0;
    while let Some((folder, depth)) = pending.pop_front() {
        let done = found
            .iter()
            .zip(wanted)
            .all(|(found, wanted)| found.is_some() || wanted.is_empty());
        looked += 1;
        if done || looked > MAX_FOLDERS {
            break;
        }
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if kind.is_dir() {
                // A virtual environment has the files of another language's packages too.
                if !name.starts_with('.')
                    && !SKIPPED.contains(&name.as_ref())
                    && !entry.path().join("pyvenv.cfg").is_file()
                {
                    pending.push_back((entry.path(), depth + 1));
                }
            } else if kind.is_file() {
                for (found, wanted) in found.iter_mut().zip(wanted) {
                    if found.is_none() && wanted.iter().any(|pattern| fits(pattern, &name)) {
                        *found = Some(depth);
                    }
                }
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "contents_test.rs"]
mod tests;
