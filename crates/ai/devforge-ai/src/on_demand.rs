//! Tools the model is told only the names of: with many of them (MCP servers bring dozens)
//! their descriptions and schemas would fill every request. It looks up the ones it needs
//! (`find_tools`) and calls them through one that is always the same (`use_tool`), so that the
//! tools of a run's requests never change and what a service keeps of them stays valid.

use serde_json::{Value, json};

use crate::agent::{Outcome, ToolSpec};
use crate::model::ToolDef;

/// Looks tools up.
pub const FIND: &str = "find_tools";
/// Calls one that was looked up.
pub const USE: &str = "use_tool";
/// The most tools one look shows.
const SHOWN: usize = 8;

/// The two tools the model is given in place of `later`.
pub fn defs(later: &[&ToolSpec]) -> [ToolDef; 2] {
    let names: Vec<&str> = later.iter().map(|tool| tool.def.name.as_str()).collect();
    [
        ToolDef {
            name: FIND.into(),
            description: format!(
                "Show what more tools do and what input they take. Look here before you say \
                 that you cannot do something, and before you call one of them with {USE}. Give \
                 the exact names if you know them, or words of what you want to do. There \
                 are:\n{}",
                names.join("\n")
            ),
            input_schema: json!({
                "type": "object",
                "properties": { "query": {
                    "type": "string", "minLength": 1,
                    "description": "Names of tools, or words that describe them, separated by spaces"
                } },
                "required": ["query"]
            }),
        },
        ToolDef {
            name: USE.into(),
            description: format!(
                "Call one of the tools {FIND} lists, with the input its schema asks for."
            ),
            input_schema: json!({
                "type": "object",
                "properties": {
                    "name": { "type": "string", "description": "The tool's exact name" },
                    "input": { "type": "object", "description": "The input of that tool" }
                },
                "required": ["name", "input"]
            }),
        },
    ]
}

/// What a call named `name` really calls: the tool inside one of [`USE`].
pub fn meant(name: &str, input: &Value) -> (String, Value) {
    let inner = input["name"].as_str().filter(|_| name == USE);
    let Some(inner) = inner else {
        return (name.to_string(), input.clone());
    };
    let given = match &input["input"] {
        Value::Null => json!({}),
        // Some models write an object within an object as text.
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| json!(text)),
        given => given.clone(),
    };
    (inner.to_string(), given)
}

/// The words of `text`, in lower case: names are split at what is not a letter or digit.
fn words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(ToString::to_string)
        .collect()
}

/// The tools of `later` that `query` asks for, the best first: named ones, else those with its
/// words in their names or descriptions.
pub fn found(later: &[&ToolSpec], query: &str) -> Outcome {
    let named: Vec<&ToolSpec> = query
        .split(|c: char| c.is_whitespace() || c == ',')
        .filter_map(|name| later.iter().find(|tool| tool.def.name == name).copied())
        .collect();
    let mut hits = named;
    if hits.is_empty() {
        let wanted = words(query);
        let mut scored: Vec<(usize, &ToolSpec)> = later
            .iter()
            .map(|tool| {
                let (name, about) = (
                    tool.def.name.to_lowercase(),
                    tool.def.description.to_lowercase(),
                );
                let score = wanted.iter().map(|word| {
                    3 * usize::from(name.contains(word)) + usize::from(about.contains(word))
                });
                (score.sum(), *tool)
            })
            .filter(|(score, _)| *score > 0)
            .collect();
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        hits = scored.into_iter().map(|(_, tool)| tool).collect();
    }
    if hits.is_empty() {
        return Outcome::error(format!(
            "No tool fits \"{}\". Try other words, or a name of the list.",
            query.trim()
        ));
    }
    let more = hits.len().saturating_sub(SHOWN);
    let mut text = String::new();
    for tool in hits.iter().take(SHOWN) {
        text.push_str(&format!(
            "{}\n{}\nInput: {}\n\n",
            tool.def.name,
            tool.def.description.trim(),
            tool.def.input_schema
        ));
    }
    if more > 0 {
        text.push_str(&format!("({more} more fit: use narrower words.)\n\n"));
    }
    text.push_str(&format!("Call one with {USE}."));
    Outcome::ok(text)
}

/// About how many tokens `tools` take in every request.
pub fn size(tools: &[&ToolSpec]) -> u64 {
    let long = |tool: &&ToolSpec| {
        tool.def.name.len() + tool.def.description.len() + tool.def.input_schema.to_string().len()
    };
    tools.iter().map(long).sum::<usize>() as u64 / 4
}

#[cfg(test)]
#[path = "on_demand_test.rs"]
mod tests;
