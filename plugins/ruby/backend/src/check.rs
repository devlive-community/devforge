//! What Ruby itself says is wrong with a file; it reads the file and runs nothing of it.

use std::path::Path;
use std::process::Command;

use devforge_native::sdk;
use serde_json::{Value, json};

const SCRIPT: &str = "begin; RubyVM::InstructionSequence.compile_file(ARGV[0]); \
    rescue SyntaxError => e; puts e.message; rescue NameError; end";

/// The mistakes Ruby finds in the file at `path`; null when it does not say in time.
pub fn check(ruby: &Path, path: &Path) -> Value {
    let mut command = Command::new(ruby);
    command
        .env_remove("RUBYOPT")
        .args(["-e", SCRIPT])
        .arg(path)
        .current_dir(std::env::temp_dir());
    let said = sdk::output(&mut command);
    said.map_or(Value::Null, |(_, said)| findings(&said, path))
}

/// `/work/a.rb:3: syntax error, unexpected end-of-input`, or since Ruby 3.4 the lines around
/// with `    | ^ unexpected 'end'` below the one it is about.
fn findings(said: &str, path: &Path) -> Value {
    let mut found: Vec<Value> = Vec::new();
    let mut add = |line: usize, column: usize, message: &str| {
        found.push(json!({
            "line": line, "column": column, "severity": "error", "message": message.trim(),
            "source": "Ruby",
        }));
    };
    let mut above = 0;
    for line in said.lines() {
        let marked = line.trim_start_matches(['>', ' ']);
        if let Some((number, _)) = marked.split_once(" |")
            && let Ok(number) = number.trim().parse()
        {
            above = number;
        } else if let Some(inner) = marked.strip_prefix("| ")
            && let Some((_, message)) = inner.split_once('^')
        {
            let message = message.trim_start_matches(['~', '^']);
            let column = inner.find('^').unwrap_or(0) + 1;
            add(above, column, message.trim_start_matches(" "));
        } else if let Some(rest) = line.strip_prefix(&format!("{}:", path.display()))
            && let Some((number, message)) = rest.split_once(':')
            && let Ok(number) = number.parse()
            && !message.contains("syntax errors found")
            && !message.contains("syntax error found")
        {
            let message = message.trim();
            add(
                number,
                1,
                message.strip_prefix("syntax error, ").unwrap_or(message),
            );
        }
    }
    json!({ "findings": found })
}

#[cfg(test)]
#[path = "check_test.rs"]
mod tests;
