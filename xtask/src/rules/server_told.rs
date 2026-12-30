//! Rule `server-told`: a plugin whose code starts a language server (`languageServer` with
//! `impl`) also tells the user when that server is not there.
//!
//! Without it a file of that language is silently only colored, which looks like a fault. The
//! code answers `{"missing": "<text key>"}` and the core does the rest, or it offers the server
//! itself: it downloads it after asking, or shows a notice with a button.

use std::path::Path;

use super::{SourceFile, Violation, is_allowed};

pub const RULE: &str = "server-told";

const POINT: &str = "[[extensions.\"org.devlive.devforge.platform.languageServer\"]]";

/// What the code has that tells or offers.
const TELLS: &[&str] = &[
    "\"missing\":",
    ".notice(",
    ".notice_project(",
    ".download(",
    "\"resources/ensure\"",
    ".is_missing(",
];

pub fn check(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    let manifests = files
        .iter()
        .filter(|file| file.path.starts_with("plugins") && file.path.ends_with("plugin.toml"));
    for manifest in manifests {
        let folder = manifest.path.parent().unwrap_or(Path::new(""));
        let code = || {
            files.iter().filter(|file| {
                file.path.starts_with(folder)
                    && file.path.extension().is_some_and(|e| e == "rs")
                    && !file.path.to_string_lossy().ends_with("_test.rs")
            })
        };
        let tells = || code().any(|file| TELLS.iter().any(|tell| file.text.contains(tell)));
        let lines: Vec<&str> = manifest.text.lines().collect();
        for (index, line) in lines.iter().enumerate() {
            if !line.starts_with(POINT) || is_allowed(line, RULE) {
                continue;
            }
            let own = lines.iter().skip(index + 1);
            let started = own
                .take_while(|line| !line.starts_with('['))
                .any(|line| line.starts_with("impl"));
            if started && !tells() {
                violations.push(Violation {
                    rule: RULE,
                    path: manifest.path.clone(),
                    line: index + 1,
                    message: "nothing tells the user when this language server is missing: \
                              answer `{\"missing\": \"<text key>\"}` or offer to install it"
                        .into(),
                });
            }
        }
    }
    violations
}

#[cfg(test)]
#[path = "server_told_test.rs"]
mod tests;
