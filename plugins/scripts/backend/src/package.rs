//! The scripts of a `package.json`.

use serde_json::Value;

use crate::Entry;

/// The scripts, in the order of the file; none while its text is no JSON.
pub fn scripts(text: &str) -> Vec<Entry> {
    let text = text.trim_start_matches('\u{feff}');
    let Ok(package) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let Some(scripts) = package["scripts"].as_object() else {
        return Vec::new();
    };
    let start = text.lines().position(|line| line.contains("\"scripts\""));
    let lines = || text.lines().enumerate().skip(start.unwrap_or_default());
    let mut found: Vec<Entry> = scripts
        .iter()
        .filter_map(|(name, command)| {
            let quoted = Value::from(name.as_str()).to_string();
            let declares = |line: &str| {
                line.match_indices(quoted.as_str())
                    .any(|(at, _)| line[at + quoted.len()..].trim_start().starts_with(':'))
            };
            let line = lines().find(|(_, line)| declares(line))?.0;
            Some(Entry {
                name: name.clone(),
                line,
                command: Some(command.as_str()?.to_string()),
                listed: true,
                ..Entry::default()
            })
        })
        .collect();
    found.sort_by_key(|entry| entry.line);
    found
}

#[cfg(test)]
#[path = "package_test.rs"]
mod tests;
