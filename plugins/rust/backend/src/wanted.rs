//! The Rust version a project asks for.

use std::path::Path;

use devforge_native::wanted::{Wanted, assigned, range, read};

pub fn wanted(project: &Path) -> Option<Wanted> {
    // rustup itself takes, and gets, the one these name.
    let pins = ["rust-toolchain", "rust-toolchain.toml"];
    if pins.iter().any(|name| project.join(name).is_file()) {
        return None;
    }
    const FILE: &str = "Cargo.toml";
    let text = read(project, FILE)?;
    let version = assigned(&text, "rust-version")?;
    let mut wanted = range(FILE, &format!(">={version}"))?;
    wanted.detail = version.to_string();
    Some(wanted)
}

#[cfg(test)]
#[path = "wanted_test.rs"]
mod tests;
