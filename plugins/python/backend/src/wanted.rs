//! The Python version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, assigned, pinned, range, read, tool_versions};

pub fn wanted(project: &Path) -> Option<Wanted> {
    pinned(project, &[".python-version"], 2)
        .or_else(|| tool_versions(project, &["python"], 2))
        .or_else(|| {
            const FILE: &str = "pyproject.toml";
            let text = read(project, FILE)?;
            // Of the standard, else of Poetry's own.
            let version = assigned(&text, "requires-python").or_else(|| assigned(&text, "python"));
            range(FILE, version?)
        })
        .or_else(|| {
            const FILE: &str = "setup.cfg";
            let text = read(project, FILE)?;
            let mut lines = text.lines();
            let version = lines.find_map(|line| {
                line.trim()
                    .strip_prefix("python_requires")?
                    .trim()
                    .strip_prefix('=')
            });
            range(FILE, version?.trim())
        })
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
