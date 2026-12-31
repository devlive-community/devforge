//! The modules a project requires, as its `go.mod` files name them, where Go keeps their
//! sources; and Go's own packages.

use std::path::{Path, PathBuf};

use devforge_native::libraries::{answer, named};
use devforge_native::sdk;
use serde_json::Value;

/// The modules the text of a `go.mod` requires, with their versions.
pub fn required(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut within = false;
    for line in text.lines() {
        let line = line.split("//").next().unwrap_or_default().trim();
        let named = if within {
            if line == ")" {
                within = false;
                continue;
            }
            line
        } else if let Some(rest) = line.strip_prefix("require") {
            let rest = rest.trim();
            if rest == "(" {
                within = true;
                continue;
            }
            rest
        } else {
            continue;
        };
        let mut words = named.split_whitespace();
        if let (Some(module), Some(version)) = (words.next(), words.next()) {
            found.push((module.trim_matches('"').to_string(), version.to_string()));
        }
    }
    found
}

/// A module's path as its folder is called: capitals are written `!a`.
fn escaped(path: &str) -> String {
    let mut text = String::with_capacity(path.len());
    for c in path.chars() {
        if c.is_ascii_uppercase() {
            text.push('!');
        }
        text.push(c.to_ascii_lowercase());
    }
    text
}

/// The libraries of the project at `root`; `cache` is where modules are kept.
fn modules(root: &Path, cache: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    for file in named(root, "go.mod") {
        let text = std::fs::read_to_string(file).unwrap_or_default();
        found.extend(required(&text).into_iter().map(|(module, version)| {
            let folder = format!("{}@{}", escaped(&module), escaped(&version));
            (format!("{module} {version}"), cache.join(folder))
        }));
    }
    found
}

/// The libraries of the project at `root`, which uses the `go` at `program`.
pub fn libraries(root: &Path, program: &Path) -> Value {
    let said = sdk::ask(program, &["env", "GOMODCACHE", "GOROOT", "GOVERSION"]);
    let said = said.unwrap_or_default();
    let mut lines = said.lines().map(str::trim);
    let (cache, home) = (lines.next(), lines.next());
    let version = lines.next().unwrap_or_default().trim_start_matches("go");
    let home = home.filter(|home| !home.is_empty());
    let own = home.map(|home| (format!("Go {version}"), Path::new(home).join("src")));
    let cache = cache.filter(|cache| !cache.is_empty());
    let found = cache.map(|cache| modules(root, Path::new(cache)));
    answer(own, found.unwrap_or_default())
}

#[cfg(test)]
#[path = "libraries_test.rs"]
mod tests;
