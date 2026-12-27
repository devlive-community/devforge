//! What Lua itself says is wrong with a file; it reads the file and runs nothing of it.

use std::path::Path;
use std::process::Command;

use devforge_native::sdk;
use serde_json::{Value, json};

const SCRIPT: &str = "local ok, said = loadfile(arg[1]) if not ok then print(said) end";

/// The mistake Lua finds in the file at `path`; null when it does not say in time.
pub fn check(lua: &Path, path: &Path) -> Value {
    let dir = std::env::temp_dir();
    let mut command = Command::new(lua);
    // The script comes from a file: with `-e`, the path would be run.
    let script = dir.join(format!("devforge-lua-check-{}.lua", std::process::id()));
    if std::fs::read_to_string(&script).ok().as_deref() != Some(SCRIPT)
        && std::fs::write(&script, SCRIPT).is_err()
    {
        return Value::Null;
    }
    command
        .env_remove("LUA_INIT")
        .arg(&script)
        .arg(path)
        .current_dir(dir);
    let said = sdk::output(&mut command);
    said.map_or(Value::Null, |(_, said)| findings(&said))
}

/// `/work/a.lua:3: unexpected symbol near ')'`; a long path is cut at its start.
fn findings(said: &str) -> Value {
    let found = said.lines().find_map(|line| {
        line.match_indices(':').find_map(|(at, _)| {
            let (number, message) = line[at + 1..].split_once(": ")?;
            let number: usize = number.parse().ok()?;
            Some(json!({
                "line": number, "column": 1, "severity": "error", "message": message.trim(),
                "source": "Lua",
            }))
        })
    });
    json!({ "findings": found.into_iter().collect::<Vec<_>>() })
}

#[cfg(test)]
#[path = "check_test.rs"]
mod tests;
