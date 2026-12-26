//! What PHP itself says is wrong with a file; it reads the file and runs nothing of it.

use std::path::Path;
use std::process::Command;

use devforge_native::sdk;
use serde_json::{Value, json};

/// The mistakes PHP finds in the file at `path`; null when it does not say in time.
pub fn check(php: &Path, path: &Path) -> Value {
    let mut command = Command::new(php);
    // No `--` before the path, which is a whole one: PHP then checks its input, again and again.
    command
        .args(["-d", "display_errors=1", "-d", "log_errors=0"])
        .args(["-d", "html_errors=0", "-l"])
        .arg(path)
        // Not the project's folder, whose settings PHP would read.
        .current_dir(std::env::temp_dir());
    let said = sdk::output(&mut command);
    said.map_or(Value::Null, |(_, said)| findings(&said))
}

/// `Parse error: syntax error, unexpected … in /work/a.php on line 3`.
fn findings(said: &str) -> Value {
    let found = said.lines().filter_map(|line| {
        let line = line.strip_prefix("PHP ").unwrap_or(line);
        let (kind, rest) = line.split_once(": ")?;
        let severity = match kind {
            "Parse error" | "Fatal error" => "error",
            "Warning" | "Deprecated" | "Notice" => "warning",
            _ => return None,
        };
        let (rest, number) = rest.rsplit_once(" on line ")?;
        let (message, _) = rest.rsplit_once(" in ")?;
        let number: usize = number.trim().parse().ok()?;
        Some(json!({
            "line": number, "column": 1, "severity": severity, "message": message.trim(),
            "source": "PHP",
        }))
    });
    json!({ "findings": found.collect::<Vec<_>>() })
}

#[cfg(test)]
#[path = "check_test.rs"]
mod tests;
