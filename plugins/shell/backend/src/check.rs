//! What ShellCheck finds in a script, when it is installed.

use std::path::Path;
use std::process::{Command, Stdio};

use devforge_base::{Error, Result};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{run, words};

#[derive(Debug, Deserialize)]
struct Report {
    comments: Vec<Comment>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    line: usize,
    end_line: usize,
    column: usize,
    end_column: usize,
    level: String,
    code: u32,
    message: String,
}

/// The findings in the file at `path`; null without ShellCheck and for shells it does not know.
pub fn check(path: &Path) -> Result<Value> {
    let Some(program) = run::on_path("shellcheck") else {
        return Ok(Value::Null);
    };
    let text = std::fs::read_to_string(path).unwrap_or_default();
    if words::is_zsh(path, &text) {
        return Ok(Value::Null);
    }
    let mut command = Command::new(program);
    // Bash unless the script says otherwise; settings files have no first line that does.
    if words::shebang(&text).is_none() && !text.contains("shellcheck shell=") {
        command.arg("--shell=bash");
    }
    command
        .args(["--format=json1", "--"])
        .arg(path)
        .stdin(Stdio::null());
    if let Some(folder) = path.parent() {
        command.current_dir(folder);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // No console window.
        command.creation_flags(0x0800_0000);
    }
    let output = command
        .output()
        .map_err(|e| Error::new("shell.check-failed").with("reason", e.to_string()))?;
    findings(&output.stdout).ok_or_else(|| {
        let reason = String::from_utf8_lossy(&output.stderr);
        let reason = reason.lines().next().unwrap_or_default().to_string();
        Error::new("shell.check-failed").with("reason", reason)
    })
}

/// ShellCheck's report as a file checker answers.
fn findings(report: &[u8]) -> Option<Value> {
    let Report { comments } = serde_json::from_slice(report).ok()?;
    let findings: Vec<Value> = comments
        .iter()
        // What is not closed the plugin marks itself, as it is typed.
        .filter(|c| c.level != "error" || c.code >= 2000)
        .map(|c| {
            let mut finding = json!({
                "line": c.line,
                "column": c.column,
                "severity": match c.level.as_str() {
                    "error" => "error",
                    "warning" => "warning",
                    _ => "info",
                },
                "message": c.message,
                "source": "ShellCheck",
                "code": format!("SC{}", c.code),
            });
            if c.line == c.end_line && c.end_column > c.column {
                finding["length"] = json!(c.end_column - c.column);
            }
            finding
        })
        .collect();
    Some(json!({ "findings": findings }))
}

#[cfg(test)]
#[path = "check_test.rs"]
mod tests;
