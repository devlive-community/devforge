//! Rule `core-languages`: the core and its page hold no list of languages.
//!
//! A language is added by a plugin alone. A list in the core leaves out every language it does not
//! know; what it says about them belongs into what plugins declare (`language` and the like).
//! Reported: several quoted languages or their file endings close together.

use std::collections::BTreeSet;

use super::{SourceFile, Violation, is_allowed};

pub const RULE: &str = "core-languages";

const PLACES: &[&str] = &["crates/app/devforge-desktop/src", "frontend/app/src"];
/// What programming languages and the endings of their files are called.
const LANGUAGES: &[&str] = &[
    "java",
    "kotlin",
    "kt",
    "scala",
    "groovy",
    "python",
    "py",
    "ruby",
    "rb",
    "rust",
    "rs",
    "go",
    "golang",
    "php",
    "lua",
    "csharp",
    "cs",
    "cpp",
    "javascript",
    "js",
    "typescript",
    "ts",
];
/// How many of them within how many lines are a list.
const MANY: usize = 3;
const NEAR: usize = 8;

/// The languages quoted in `line`, or that are keys of it.
fn named(line: &str) -> impl Iterator<Item = &'static str> {
    let code = line.trim_start();
    let comment = code.starts_with("//") || code.starts_with('*');
    let words: BTreeSet<&str> = if comment {
        BTreeSet::new()
    } else {
        let quoted = code.split(['"', '\'']).skip(1).step_by(2);
        let key = code.split_once(':').map(|(key, _)| key.trim());
        quoted
            .map(|w| w.trim_start_matches('.'))
            .chain(key)
            .collect()
    };
    let known = LANGUAGES.iter().copied();
    known.filter(move |language| words.contains(language))
}

pub fn check(files: &[SourceFile]) -> Vec<Violation> {
    let mut violations = Vec::new();
    for file in files {
        let path = file.path.to_string_lossy().replace('\\', "/");
        let code = [".rs", ".ts", ".tsx"].iter().any(|e| path.ends_with(e));
        let test = path.contains("_test.") || path.contains(".test.") || path.contains("/tests/");
        if !code || test || !PLACES.iter().any(|place| path.starts_with(place)) {
            continue;
        }
        let lines: Vec<&str> = file.text.lines().collect();
        let mut next = 0;
        for (index, line) in lines.iter().enumerate() {
            if index < next || named(line).next().is_none() {
                continue;
            }
            let near = lines.iter().skip(index).take(NEAR);
            let found: BTreeSet<_> = near.flat_map(|line| named(line)).collect();
            let before = index.checked_sub(1).and_then(|at| lines.get(at));
            let allowed = is_allowed(line, RULE) || before.is_some_and(|b| is_allowed(b, RULE));
            if found.len() >= MANY {
                next = index + NEAR;
                if !allowed {
                    violations.push(Violation {
                        rule: RULE,
                        path: file.path.clone(),
                        line: index + 1,
                        message: "a list of languages: let plugins declare it instead, so that \
                                  a new language needs no change here"
                            .into(),
                    });
                }
            }
        }
    }
    violations
}

#[cfg(test)]
#[path = "core_languages_test.rs"]
mod tests;
