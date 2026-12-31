//! The gems a project uses, as its `Gemfile.lock` names them, where they are installed; and
//! Ruby's own library.

use std::path::{Path, PathBuf};

use devforge_native::libraries::{answer, named};
use devforge_native::sdk;
use serde_json::Value;

const ASK: &str = "puts RUBY_VERSION, RbConfig::CONFIG['rubylibdir'], Gem.path";

/// The gems the text of a `Gemfile.lock` settles on: `name-version`, as their folders are called,
/// with the name shown.
pub fn locked(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for line in text.lines() {
        // Four spaces: a gem; more: what it needs.
        let Some(gem) = line
            .strip_prefix("    ")
            .filter(|gem| !gem.starts_with(' '))
        else {
            continue;
        };
        if let Some((name, version)) = gem.trim_end_matches(')').split_once(" (") {
            found.push((format!("{name} {version}"), format!("{name}-{version}")));
        }
    }
    found
}

/// The libraries of the project at `root`, which uses the Ruby at `program`.
pub fn libraries(root: &Path, program: &Path) -> Value {
    let said = sdk::ask_without(program, &["-e", ASK], &["RUBYOPT", "RUBYLIB"]).unwrap_or_default();
    let mut lines = said.lines().map(str::trim);
    let version = lines.next().unwrap_or_default();
    let own = lines.next().map(PathBuf::from);
    let folders: Vec<PathBuf> = lines.map(|path| Path::new(path).join("gems")).collect();
    let own = own.map(|own| (format!("Ruby {version}"), own));
    let mut found = Vec::new();
    for lock in named(root, "Gemfile.lock") {
        let text = std::fs::read_to_string(lock).unwrap_or_default();
        for (name, folder) in locked(&text) {
            let mut kept = folders.iter().map(|gems| gems.join(&folder));
            if let Some(kept) = kept.find(|kept| kept.is_dir()) {
                found.push((name, kept));
            }
        }
    }
    answer(own, found)
}

#[cfg(test)]
#[path = "libraries_test.rs"]
mod tests;
