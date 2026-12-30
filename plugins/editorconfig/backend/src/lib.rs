//! The .editorconfig plugin's code: `style` of the file style point, what the rules of a
//! project say about a file, and `completion` and `hover` of its language service.

mod glob;
mod keys;
mod rules;

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_process_sdk::{Cx, Plugin};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The .editorconfig plugin as the IDE runs it.
#[derive(Debug, Default)]
pub struct EditorconfigPlugin;

#[derive(Debug, Deserialize)]
struct StyleArgs {
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct TextArgs {
    text: String,
    offset: usize,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

impl Plugin for EditorconfigPlugin {
    fn call_extension(
        &self,
        _host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            ("rules", "style") => {
                let StyleArgs { path } = parse(args)?;
                Ok(rules::style(&rules::properties(&path)))
            }
            ("keys", "completion") => {
                let TextArgs { text, offset } = parse(args)?;
                Ok(json!({ "items": keys::complete(&text, offset) }))
            }
            ("keys", "hover") => {
                let TextArgs { text, offset } = parse(args)?;
                Ok(keys::hover(&text, offset).unwrap_or(Value::Null))
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }
}
