//! Rule `rust-inline-tests`: Rust tests live in separate `*_test.rs` files.
//!
//! Allowed shape at the end of a module:
//! `#[cfg(test)] #[path = "name_test.rs"] mod tests;`

use super::{SourceFile, Violation, is_allowed};

pub const RULE: &str = "rust-inline-tests";

pub fn check(files: &[SourceFile]) -> Vec<Violation> {
    files
        .iter()
        .filter(|file| file.path.extension().is_some_and(|ext| ext == "rs"))
        .flat_map(|file| {
            find_inline_test_modules(&file.text)
                .into_iter()
                .map(|line| Violation {
                    rule: RULE,
                    path: file.path.clone(),
                    line,
                    message: "move this test module into a separate *_test.rs file".into(),
                })
        })
        .collect()
}

/// Returns 1-based line numbers of `mod name {` blocks gated by `#[cfg(test)]`.
pub fn find_inline_test_modules(text: &str) -> Vec<usize> {
    let mut hits = Vec::new();
    let mut gated_by_test = false;
    for (index, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with("//") {
            continue;
        }
        if line.starts_with("#[") {
            if line.replace(' ', "").starts_with("#[cfg(test)]") {
                gated_by_test = true;
            }
            continue;
        }
        if gated_by_test && opens_inline_module(line) && !is_allowed(raw, RULE) {
            hits.push(index + 1);
        }
        gated_by_test = false;
    }
    hits
}

fn opens_inline_module(line: &str) -> bool {
    let rest = line.strip_prefix("pub ").unwrap_or(line);
    let Some(rest) = rest.strip_prefix("mod ") else {
        return false;
    };
    let name_end = rest
        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    rest[name_end..].trim_start().starts_with('{')
}

#[cfg(test)]
#[path = "inline_tests_test.rs"]
mod tests;
