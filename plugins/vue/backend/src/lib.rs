//! The Vue plugin's own code: how the IDE starts the language server for components, in the
//! projects the user allowed that for (see [`checker`]).

pub mod checker;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use devforge_base::{Error, Result};
use devforge_node::node::Node;
use devforge_node::tool::{Meaning, Tool};
use devforge_node::worker::lock;
use devforge_process_sdk::{Cx, Host, Plugin};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// The language server's id in the manifest, and its implementation's.
const VUE: &str = "vue";
/// The setting that turns it off.
const ENABLED: &str = "vue.enabled";

#[derive(Debug, Default)]
struct State {
    /// The projects whose server starts once the user allows it.
    waiting: BTreeSet<PathBuf>,
    /// Those whose server was started.
    started: BTreeSet<PathBuf>,
    /// The projects told that components need more than they have.
    without: BTreeSet<PathBuf>,
}

#[derive(Debug)]
pub struct VuePlugin {
    data: Option<PathBuf>,
    tool: Tool,
    state: Mutex<State>,
}

#[derive(Debug, Deserialize)]
struct LaunchArgs {
    project: PathBuf,
}

fn parse<T: DeserializeOwned>(args: Value) -> Result<T> {
    serde_json::from_value(args)
        .map_err(|e| Error::new("plugin.params.invalid").with("reason", e.to_string()))
}

/// Has the server of `project` started (anew).
fn start(host: &Host, project: &Path) {
    let args = json!({ "project": project, "server": VUE });
    if let Err(error) = host.request("language/start", args) {
        eprintln!("devforge-vue: {error}");
    }
}

impl VuePlugin {
    /// The plugin with the data folder the IDE gave its process.
    pub fn new() -> Self {
        let data = std::env::var_os("DEVFORGE_PLUGIN_DATA").map(PathBuf::from);
        Self {
            tool: Tool::new(ENABLED, data.as_deref()),
            data,
            state: Mutex::default(),
        }
    }

    /// How to start the server for the components of `project`, once its tools may run.
    fn launch(&self, host: &Host, project: &Path) -> Result<Value> {
        let waiting = json!({ "waiting": true });
        let Some(checker) = checker::checker(project) else {
            if self.tool.is_on(host) && lock(&self.state).without.insert(project.to_path_buf()) {
                self.tool.is_missing(host, project);
            }
            return Ok(waiting);
        };
        // Told first, so that the answer finds it.
        lock(&self.state).waiting.insert(project.to_path_buf());
        if !self.tool.may_run(host, project) {
            return Ok(waiting);
        }
        {
            let mut state = lock(&self.state);
            state.waiting.remove(project);
            state.started.insert(project.to_path_buf());
        }
        let data = self
            .data
            .as_deref()
            .ok_or_else(|| Error::new("vue.io").with("reason", "no data folder"))?;
        let node = Node::of_project(host, project);
        checker::answer(data, &checker, &|name| node.find(name))
    }
}

impl Default for VuePlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl Plugin for VuePlugin {
    fn call_extension(
        &self,
        host: &Cx,
        implementation: &str,
        method: &str,
        args: Value,
    ) -> Result<Value> {
        match (implementation, method) {
            (VUE, "launch") => {
                let LaunchArgs { project } = parse(args)?;
                self.launch(host, &project)
            }
            _ => Err(Error::new("plugin.extension.unsupported")
                .with("implementation", implementation)
                .with("method", method)),
        }
    }

    fn event(&self, cx: &Cx, topic: &str, event: Value) {
        let host = cx.host();
        match self.tool.event(host, topic, &event) {
            Meaning::Nothing | Meaning::Off => {}
            Meaning::On => {
                let waiting = std::mem::take(&mut lock(&self.state).waiting);
                waiting.iter().for_each(|project| start(host, project));
            }
            Meaning::Runtime(project) => {
                if lock(&self.state).started.contains(&project) {
                    start(host, &project);
                }
            }
        }
    }
}
