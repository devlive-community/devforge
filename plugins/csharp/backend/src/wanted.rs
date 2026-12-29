//! The .NET SDK a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, pin, range, read};

pub fn wanted(project: &Path) -> Option<Wanted> {
    const FILE: &str = "global.json";
    let file: serde_json::Value = serde_json::from_str(&read(project, FILE)?).ok()?;
    let version = file["sdk"]["version"].as_str()?;
    match file["sdk"]["rollForward"].as_str() {
        Some("major" | "latestMajor") => range(FILE, &format!(">={version}")),
        Some("minor" | "latestMinor") => pin(FILE, version, 1),
        _ => pin(FILE, version, 2),
    }
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
