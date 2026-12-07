//! Rule `forbidden-words`: committed content never positions DevForge against other products.
//!
//! Code, comments, docs, tests and commit messages describe what DevForge does on its own
//! terms. Functional mentions (for example a settings importer for a third-party format) must
//! carry an allow marker with a reason.

use std::path::Path;

use super::{SourceFile, Violation, is_allowed};

pub const RULE: &str = "forbidden-words";

/// Matched case-insensitively anywhere in a line.
const PHRASES: &[&str] = &[
    "对标",
    "仿照",
    "照抄",
    "替代品",
    "intellij",
    "jetbrains",
    "vs code",
    "vscode",
    "visual studio code",
    "eclipse ide",
    "clone of",
    "inspired by",
];

/// Matched case-sensitively as a whole word (the plain English word "idea" stays allowed).
const WORDS: &[&str] = &["IDEA"];

/// The rule definition itself has to spell the phrases out.
const EXEMPT_FILES: &[&str] = &[
    "xtask/src/rules/forbidden_words.rs",
    "xtask/src/rules/forbidden_words_test.rs",
];

pub fn check(files: &[SourceFile]) -> Vec<Violation> {
    files
        .iter()
        .filter(|file| !is_exempt(&file.path))
        .flat_map(|file| {
            file.text
                .lines()
                .enumerate()
                .filter_map(|(index, line)| {
                    find_forbidden(line).map(|phrase| Violation {
                        rule: RULE,
                        path: file.path.clone(),
                        line: index + 1,
                        message: format!(
                            "remove the comparison wording `{phrase}`; describe DevForge on its own terms"
                        ),
                    })
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// Returns the first forbidden phrase found in `line`, unless the line is allow-listed.
pub fn find_forbidden(line: &str) -> Option<&'static str> {
    if is_allowed(line, RULE) {
        return None;
    }
    let lower = line.to_lowercase();
    if let Some(phrase) = PHRASES.iter().find(|phrase| lower.contains(*phrase)) {
        return Some(phrase);
    }
    WORDS
        .iter()
        .find(|word| contains_whole_word(line, word))
        .copied()
}

fn contains_whole_word(line: &str, word: &str) -> bool {
    line.match_indices(word).any(|(start, _)| {
        let before = line[..start].chars().next_back();
        let after = line[start + word.len()..].chars().next();
        !before.is_some_and(is_word_char) && !after.is_some_and(is_word_char)
    })
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether `path` is left out: the rule's own files, and third-party code copied unchanged
/// into a `vendor/` folder (its words are its authors', not DevForge's).
pub fn is_exempt(path: &Path) -> bool {
    let normalized = path.to_string_lossy().replace('\\', "/");
    EXEMPT_FILES.iter().any(|exempt| normalized == *exempt)
        || normalized.starts_with("vendor/")
        || normalized.contains("/vendor/")
}

#[cfg(test)]
#[path = "forbidden_words_test.rs"]
mod tests;
