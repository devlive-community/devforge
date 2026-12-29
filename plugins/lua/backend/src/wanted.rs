//! The Lua version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, pinned, tool_versions};

pub fn wanted(project: &Path) -> Option<Wanted> {
    pinned(project, &[".lua-version"], 2).or_else(|| tool_versions(project, &["lua"], 2))
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
