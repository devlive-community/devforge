//! The Go version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, pinned, range, read, tool_versions};

pub fn wanted(project: &Path) -> Option<Wanted> {
    let module = ["go.work", "go.mod"].iter().find_map(|file| {
        let text = read(project, file)?;
        let version = text
            .lines()
            .find_map(|line| line.trim().strip_prefix("go "))?;
        let version = version.split_whitespace().next()?;
        let mut wanted = range(file, &format!(">={version}"))?;
        wanted.detail = format!("go {version}");
        Some(wanted)
    });
    pinned(project, &[".go-version"], 2)
        .or_else(|| tool_versions(project, &["go", "golang"], 2))
        .or(module)
}

/// Whether the Go of `version` gets the one a module asks for by itself.
pub fn gets_others(version: &str) -> bool {
    let mut numbers = version
        .split('.')
        .map(|part| part.parse::<u32>().unwrap_or(0));
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0)) >= (1, 21)
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
