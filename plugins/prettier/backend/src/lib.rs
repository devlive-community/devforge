//! The Prettier plugin's own code: formats files with the Prettier a project uses, in the
//! projects the user allowed that for (see [`format`]).

pub mod format;

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_ignore::Reach;
use devforge_node::node::Node;
use devforge_node::tool::{Meaning, Tool};
use devforge_process_sdk::{Cx, Host, Plugin};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::format::Formatters;

/// The implementation in the manifest.
const PRETTIER: &str = "prettier";
/// The language service of `.prettierignore`.
const IGNORE: &str = "ignore";
/// The setting that turns it off.
const ENABLED: &str = "prettier.enabled";

#[derive(Debug)]
pub struct PrettierPlugin {
    tool: Tool,
    formatters: Formatters,
}

#[derive(Debug, Deserialize)]
struct FormatArgs {
    path: PathBuf,
    text: String,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

fn unsupported(implementation: &str, method: &str) -> Error {
    Error::new("plugin.extension.unsupported")
        .with("implementation", implementation)
        .with("method", method)
}

impl PrettierPlugin {
    /// The plugin with the data folder the IDE gave its process.
    pub fn new() -> Self {
        let data = std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from);
        Self {
            tool: Tool::new(ENABLED, data.as_deref()),
            formatters: Formatters::default(),
        }
    }

    /// A file as the project's Prettier writes it; files of projects without one are left to
    /// other formatters.
    fn format(&self, host: &Host, args: &FormatArgs) -> Result<Value> {
        let pass = json!({ "pass": true });
        let Some(project) = self.tool.project_of(&args.path) else {
            return Ok(pass);
        };
        let Some(folder) = format::installed(&project, &args.path) else {
            return Ok(pass);
        };
        if !self.tool.may_run(host, &project) {
            let asking = self.tool.is_asking(&project) && self.tool.is_on(host);
            return Ok(if asking {
                json!({ "reason": "asked" })
            } else {
                pass
            });
        }
        let node = Node::of_project(host, &project)
            .find("node")
            .ok_or_else(|| Error::new("prettier.node-missing"))?;
        self.formatters
            .format(&node, &folder, &args.path, &args.text)
    }
}

impl Default for PrettierPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for PrettierPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (PRETTIER, "format") => self.format(host, &parse(args)?),
            (IGNORE, "completion") => devforge_ignore::answer(args, Reach::Everywhere),
            _ => Err(unsupported(implementation, method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        match self.tool.event(cx.host(), topic, &event) {
            Meaning::Nothing | Meaning::On => {}
            Meaning::Off | Meaning::Runtime(_) => self.formatters.stop(),
        }
    }
}
