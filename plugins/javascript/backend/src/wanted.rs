//! The Node.js version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, pin, pinned, range, read, tool_versions};

pub fn wanted(project: &Path) -> Option<Wanted> {
    pinned(project, &[".nvmrc", ".node-version"], 1)
        .or_else(|| tool_versions(project, &["nodejs", "node"], 1))
        .or_else(|| {
            const FILE: &str = "package.json";
            let package: serde_json::Value = serde_json::from_str(&read(project, FILE)?).ok()?;
            let volta = package["volta"]["node"].as_str();
            volta
                .and_then(|version| pin(FILE, version, 1))
                .or_else(|| range(FILE, package["engines"]["node"].as_str()?))
        })
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
