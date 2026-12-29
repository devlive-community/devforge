//! What the MCP servers offer besides tools: resources, which `@resource:<server>:<uri>` puts
//! into a task, and prompts, called as `/<server>:<prompt> words`.

use std::path::Path;
use std::sync::Arc;

use devforge_ai::{ContextItem, Priority};
use devforge_base::{Error, Result};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::ai_mcp::{Connected, McpServers};
use crate::mcp::{McpPrompt, result_text};

/// A resource, for the list of what can be mentioned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Offered {
    pub name: String,
    pub server: String,
    pub uri: String,
    /// What stands after `@resource:`.
    pub argument: String,
}

/// A prompt, for the list of what can be called.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Callable {
    /// `<server>:<prompt>`.
    pub name: String,
    pub description: String,
    /// The arguments it takes, `<needed>` or `[left out at will]`.
    pub arguments: String,
}

/// `uri` as a mention can hold it: what would end the mention is escaped.
pub fn written(uri: &str) -> String {
    let ends =
        |c: char| c.is_whitespace() || c == '%' || "，。、；：！？（）【】「」『』".contains(c);
    let mut out = String::with_capacity(uri.len());
    let last = uri.chars().count().saturating_sub(1);
    for (i, c) in uri.chars().enumerate() {
        // A `%` stays: addresses have them already.
        if (ends(c) && c != '%') || (i == last && ",.;:!?)]".contains(c)) {
            let mut bytes = [0; 4];
            for byte in c.encode_utf8(&mut bytes).bytes() {
                out.push_str(&format!("%{byte:02X}"));
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The words after a prompt's name as its arguments: `name=value` by name, the others in order,
/// the last one taking what is left. Quotes keep words together. Errors:
/// `mcp.prompt-arguments` (`prompt`, `missing`).
pub fn arguments(prompt: &McpPrompt, words: &str) -> Result<Map<String, Value>> {
    let mut given = Map::new();
    let mut left = words.trim();
    let mut open: Vec<&str> = prompt.arguments.iter().map(|a| a.name.as_str()).collect();
    while !left.is_empty() && !open.is_empty() {
        let named = left
            .split_once('=')
            .and_then(|(name, rest)| Some((open.iter().position(|one| *one == name)?, rest)));
        let (at, rest) = named.unwrap_or((0, left));
        let name = open.remove(at);
        let (value, after) = if let Some(quoted) = rest.strip_prefix('"')
            && let Some((value, after)) = quoted.split_once('"')
        {
            (value, after)
        } else if open.is_empty() {
            (rest, "")
        } else {
            rest.split_once(char::is_whitespace).unwrap_or((rest, ""))
        };
        given.insert(name.to_string(), value.into());
        left = after.trim_start();
    }
    let missing: Vec<&str> = prompt
        .arguments
        .iter()
        .filter(|a| a.required && !given.contains_key(&a.name))
        .map(|a| a.name.as_str())
        .collect();
    if missing.is_empty() {
        return Ok(given);
    }
    Err(Error::new("mcp.prompt-arguments")
        .with("prompt", prompt.name.clone())
        .with("missing", missing.join(", ")))
}

/// The messages of a prompt as one text.
fn told(answer: &Value) -> String {
    let messages = answer["messages"].as_array().into_iter().flatten();
    let texts: Vec<String> = messages
        .map(|message| {
            let text = result_text(&serde_json::json!({ "content": [message["content"]] }));
            match message["role"].as_str() {
                Some("assistant") => format!("(You said:) {text}"),
                _ => text,
            }
        })
        .collect();
    texts.join("\n\n")
}

impl McpServers {
    /// The servers to list from: none where AI is off.
    fn asked_for(&self, root: &Path) -> Vec<(String, Arc<Connected>)> {
        if self.allowed(root) {
            self.reached(root)
        } else {
            Vec::new()
        }
    }

    /// The resources of `root`'s servers, connecting those not yet connected.
    pub fn resources(&self, root: &Path) -> Vec<Offered> {
        let mut all = Vec::new();
        for (server, connected) in self.asked_for(root) {
            for resource in connected.lists().resources {
                all.push(Offered {
                    argument: format!("{server}:{}", written(&resource.uri)),
                    name: resource.title.unwrap_or(resource.name),
                    server: server.clone(),
                    uri: resource.uri,
                });
            }
        }
        all
    }

    /// The resource `argument` (`<server>:<uri>`) names. Errors: `mcp.resource-unknown`
    /// (`resource`), `mcp.resource-no-text` (`resource`).
    pub fn resource(&self, root: &Path, argument: &str) -> Result<ContextItem> {
        let unknown = || Error::new("mcp.resource-unknown").with("resource", argument);
        let (server, uri) = argument.split_once(':').ok_or_else(unknown)?;
        let connected = self.named(root, server)?.ok_or_else(unknown)?;
        let found = connected.lists().resources;
        let resource = found.into_iter().find(|one| written(&one.uri) == uri);
        // One that is not listed can still be there: servers describe some by a pattern only.
        let (title, uri) = match resource {
            Some(one) => (one.title.unwrap_or(one.name), one.uri),
            None => (uri.to_string(), uri.to_string()),
        };
        let text = connected.client.read_resource(&uri)?;
        if text.is_empty() {
            return Err(Error::new("mcp.resource-no-text").with("resource", title));
        }
        Ok(ContextItem {
            kind: "resource".into(),
            title: format!("{server}: {title}"),
            text,
            origin: None,
            priority: Priority::Mentioned,
            weight: 1.0,
            truncated: false,
        })
    }

    /// The prompts of `root`'s servers, connecting those not yet connected.
    pub fn prompts(&self, root: &Path) -> Vec<Callable> {
        let mut all = Vec::new();
        for (server, connected) in self.asked_for(root) {
            for prompt in connected.lists().prompts {
                // A name with spaces cannot be typed after the slash.
                if prompt.name.contains(char::is_whitespace) {
                    continue;
                }
                let arguments: Vec<String> = prompt
                    .arguments
                    .iter()
                    .map(|a| {
                        if a.required {
                            format!("<{}>", a.name)
                        } else {
                            format!("[{}]", a.name)
                        }
                    })
                    .collect();
                all.push(Callable {
                    name: format!("{server}:{}", prompt.name),
                    description: prompt.description.or(prompt.title).unwrap_or_default(),
                    arguments: arguments.join(" "),
                });
            }
        }
        all
    }

    /// What `text` stands for when it calls a prompt of a server (`/server:prompt words`): what
    /// to tell the model along with the words.
    pub fn called(&self, root: &Path, text: &str) -> Result<Option<String>> {
        let Some(call) = text.trim().strip_prefix('/') else {
            return Ok(None);
        };
        let (name, words) = call.split_once(char::is_whitespace).unwrap_or((call, ""));
        let Some((server, prompt)) = name.split_once(':') else {
            return Ok(None);
        };
        let Some(connected) = self.named(root, server)? else {
            return Ok(None);
        };
        let prompts = connected.lists().prompts;
        let Some(prompt) = prompts.into_iter().find(|one| one.name == prompt) else {
            return Ok(None);
        };
        let given = arguments(&prompt, words)?;
        let answer = connected.client.prompt(&prompt.name, &given)?;
        Ok(Some(format!(
            "<instructions path=\"/{name}\">\n{}\n</instructions>",
            told(&answer)
        )))
    }
}

#[cfg(test)]
#[path = "ai_mcp_offers_test.rs"]
mod tests;
