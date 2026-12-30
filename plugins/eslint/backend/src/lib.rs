//! The ESLint plugin's own code: checks files with the ESLint a project has installed, in the
//! projects the user allowed that for, and offers its fixes (see [`lint`]).

pub mod lint;

use std::path::PathBuf;

use devforge_base::{Error, Result};
use devforge_ignore::Reach;
use devforge_node::node::Node;
use devforge_node::tool::{Meaning, Tool};
use devforge_process_sdk::{Cx, Host, Plugin};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::lint::Linters;

/// The implementation in the manifest.
const ESLINT: &str = "eslint";
/// The language service of `.eslintignore`.
const IGNORE: &str = "ignore";
/// The setting that turns it off.
const ENABLED: &str = "eslint.enabled";

#[derive(Debug)]
pub struct EslintPlugin {
    tool: Tool,
    linters: Linters,
}

#[derive(Debug, Deserialize)]
struct CheckArgs {
    project: PathBuf,
    path: PathBuf,
}

#[derive(Debug, Deserialize)]
struct FixArgs {
    path: PathBuf,
    text: String,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    fix: String,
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

impl EslintPlugin {
    /// The plugin with the data folder the IDE gave its process.
    pub fn new() -> Self {
        let data = std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from);
        Self {
            tool: Tool::new(ENABLED, data.as_deref()),
            linters: Linters::default(),
        }
    }

    /// What the project's ESLint finds in a file, once the user allowed it to run.
    fn check(&self, host: &Host, args: &CheckArgs) -> Result<Value> {
        let Some(setup) = lint::setup(&args.project, &args.path) else {
            return Ok(Value::Null);
        };
        if !self.tool.may_run(host, &args.project) {
            return Ok(Value::Null);
        }
        let outcome = Node::of_project(host, &args.project)
            .find("node")
            .ok_or_else(|| Error::new("eslint.node-missing"))
            .and_then(|node| self.linters.check(&node, &setup, &args.path));
        let reason = outcome.as_ref().err().map(|error| {
            let reason = error.params().get("reason");
            reason.map_or_else(|| error.to_string(), ToString::to_string)
        });
        self.tool.outcome(host, &args.project, reason.as_deref());
        outcome
    }
}

impl Default for EslintPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for EslintPlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (ESLINT, "check") => self.check(host, &parse(args)?),
            (ESLINT, "quickFixes") => {
                let args: FixArgs = parse(args)?;
                Ok(self.linters.fixes(&args.path, &args.text, args.offset))
            }
            (ESLINT, "quickFix") => {
                let args: FixArgs = parse(args)?;
                Ok(self.linters.fix(&args.path, &args.text, &args.fix))
            }
            (IGNORE, "completion") => devforge_ignore::answer(args, Reach::Everywhere),
            _ => Err(unsupported(implementation, method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let host = cx.host();
        match self.tool.event(host, topic, &event) {
            Meaning::Nothing => return,
            Meaning::On => {}
            Meaning::Off | Meaning::Runtime(_) => self.linters.stop(),
        }
        if let Err(error) = host.check_files() {
            eprintln!("devforge-eslint: open files are not checked again: {error}");
        }
    }
}
