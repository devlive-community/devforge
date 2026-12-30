//! Convention scanner: repository rules that rustfmt and clippy cannot express.
//!
//! A single line can opt out of a rule with the marker `df-allow: <rule-id> <reason>`
//! (inside a comment). The reason is mandatory so every exception is explained.

mod core_languages;
mod forbidden_words;
mod inline_tests;
mod layer_deps;
mod plugin_independence;
mod plugin_texts;
mod server_told;

use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::shell;

/// One rule violation at a file position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Violation {
    pub rule: &'static str,
    pub path: PathBuf,
    pub line: usize,
    pub message: String,
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}: [{}] {}",
            self.path.display(),
            self.line,
            self.rule,
            self.message
        )
    }
}

/// A text file of the repository, loaded once and shared by every line-based rule.
pub struct SourceFile {
    pub path: PathBuf,
    pub text: String,
}

/// Returns true when `line` carries an allow marker for `rule` followed by a reason.
pub fn is_allowed(line: &str, rule: &str) -> bool {
    let Some(start) = line.find("df-allow:") else {
        return false;
    };
    let mut parts = line[start + "df-allow:".len()..].split_whitespace();
    parts.next() == Some(rule) && parts.next().is_some()
}

/// `cargo xtask rules [--file <path>]...`
pub fn run(args: &[String]) -> Result<(), String> {
    let explicit = explicit_files(args)?;
    let violations = if explicit.is_empty() {
        scan_repository()?
    } else {
        let files = load_files(&explicit)?;
        forbidden_words::check(&files)
    };
    report(&violations)
}

fn explicit_files(args: &[String]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    let mut iter = args.iter();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "--file" => {
                let path = iter.next().ok_or("--file needs a path")?;
                files.push(PathBuf::from(path));
            }
            other => return Err(format!("unknown rules argument: {other}")),
        }
    }
    Ok(files)
}

/// Runs every rule over the repository; used by `cargo xtask check`.
pub fn scan_repository() -> Result<Vec<Violation>, String> {
    let root = shell::repo_root();
    let files = load_files(&repository_files(&root)?)?;
    let mut violations = Vec::new();
    violations.extend(inline_tests::check(&files));
    violations.extend(forbidden_words::check(&files));
    violations.extend(plugin_independence::check(&files));
    violations.extend(plugin_texts::check(&files));
    violations.extend(server_told::check(&files));
    violations.extend(core_languages::check(&files));
    violations.extend(layer_deps::check(&root)?);
    Ok(violations)
}

pub fn report(violations: &[Violation]) -> Result<(), String> {
    if violations.is_empty() {
        println!("convention rules: ok");
        return Ok(());
    }
    for violation in violations {
        eprintln!("{violation}");
    }
    Err(format!("{} convention violation(s)", violations.len()))
}

/// Tracked and untracked-but-not-ignored files, so new files are checked before staging.
fn repository_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let output = Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ])
        .current_dir(root)
        .output()
        .map_err(|err| format!("failed to run git ls-files: {err}"))?;
    if !output.status.success() {
        return Err("git ls-files failed; run inside the repository".into());
    }
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|entry| !entry.is_empty())
        .map(|entry| root.join(String::from_utf8_lossy(entry).as_ref()))
        .filter(|path| path.is_file())
        .collect())
}

fn load_files(paths: &[PathBuf]) -> Result<Vec<SourceFile>, String> {
    let root = shell::repo_root();
    let mut files = Vec::new();
    for path in paths {
        let bytes =
            std::fs::read(path).map_err(|err| format!("cannot read {}: {err}", path.display()))?;
        // Binary files are skipped: rules only look at text.
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let display = path.strip_prefix(&root).unwrap_or(path).to_path_buf();
        files.push(SourceFile {
            path: display,
            text,
        });
    }
    Ok(files)
}

#[cfg(test)]
#[path = "mod_test.rs"]
mod tests;
