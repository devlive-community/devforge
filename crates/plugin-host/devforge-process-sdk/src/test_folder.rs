//! What a run configuration type with `folders = true` is asked `folder` with: a folder of the
//! project and the files in it that may have tests.

use std::path::{Path, PathBuf};

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TestFolder {
    pub project: PathBuf,
    pub path: PathBuf,
    /// The files below `path` with the endings the type names.
    pub files: Vec<PathBuf>,
}

impl TestFolder {
    /// What `read` finds in the files, given their path and text; files that cannot be read are
    /// left out.
    pub fn found<'a, T>(
        &'a self,
        mut read: impl FnMut(&'a Path, &str) -> Option<T> + 'a,
    ) -> impl Iterator<Item = T> + 'a {
        self.files.iter().filter_map(move |file| {
            let text = std::fs::read_to_string(file).ok()?;
            read(file, &text)
        })
    }

    /// Whether `tests` holds for a file.
    pub fn has(&self, tests: impl Fn(&Path, &str) -> bool) -> bool {
        self.found(|path, text| tests(path, text).then_some(()))
            .next()
            .is_some()
    }

    /// The folder from the project's, with `/`: what a configuration of it is called.
    pub fn name(&self) -> Option<String> {
        let inner = self.path.strip_prefix(&self.project).ok()?.components();
        let parts: Vec<_> = inner.map(|c| c.as_os_str().to_string_lossy()).collect();
        Some(parts.join("/")).filter(|name| !name.is_empty())
    }
}

/// The parts, split at `between`, that all of `names` begin with, joined again.
pub fn shared_start<'a>(names: impl IntoIterator<Item = &'a str>, between: &str) -> Option<String> {
    let mut names = names.into_iter();
    let split = |name: &'a str| -> Vec<&'a str> {
        name.split(between)
            .filter(|part| !part.is_empty())
            .collect()
    };
    let mut start = split(names.next()?);
    for name in names {
        let same = start
            .iter()
            .zip(split(name))
            .take_while(|(one, other)| **one == *other)
            .count();
        start.truncate(same);
    }
    Some(start.join(between))
}

#[cfg(test)]
#[path = "test_folder_test.rs"]
mod tests;
