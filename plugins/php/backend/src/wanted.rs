//! The PHP version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, pinned, range, read, tool_versions};

pub fn wanted(project: &Path) -> Option<Wanted> {
    pinned(project, &[".php-version"], 2)
        .or_else(|| tool_versions(project, &["php"], 2))
        .or_else(|| {
            const FILE: &str = "composer.json";
            let package: serde_json::Value = serde_json::from_str(&read(project, FILE)?).ok()?;
            range(FILE, package["require"]["php"].as_str()?)
        })
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
