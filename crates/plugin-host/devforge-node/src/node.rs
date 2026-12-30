//! The Node.js of a project, and the programs beside it.

use std::path::{Path, PathBuf};

use devforge_native::chosen::within;
use devforge_native::programs::{path_with, variable};
use devforge_native::sdk::{self, REGISTRY, REGISTRY_TIMEOUT};
use devforge_process_sdk::Host;
use serde_json::{Value, json};

/// The kind of toolchain it is.
pub const KIND: &str = "node";

/// Finds a program by its name.
pub type Find<'a> = dyn Fn(&str) -> Option<PathBuf> + 'a;

/// The program `name` on the `PATH`.
pub fn on_path(name: &str) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) {
        &[".exe", ".cmd"]
    } else {
        &[""]
    };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| endings.iter().map(move |e| dir.join(format!("{name}{e}"))))
        .find(|candidate| candidate.is_file())
}

/// The Node.js of a project.
#[derive(Debug, Clone, Default)]
pub struct Node {
    /// Of the runtime chosen for it; none for the one on the `PATH`.
    program: Option<PathBuf>,
}

impl Node {
    /// The one `bound` says, the registry's answer.
    pub fn of(bound: &Value) -> Self {
        Self {
            program: sdk::program(bound, "node"),
        }
    }

    /// The one the project at `project` uses, as the toolchains plugin says: its own, else the
    /// default; the one on the `PATH` without that plugin.
    pub fn of_project(host: &Host, project: &Path) -> Self {
        let ask = |method: &str, args: Value| {
            host.call_service(REGISTRY, method, args, REGISTRY_TIMEOUT)
                .unwrap_or_default()
        };
        let own = ask("bound", json!({ "project": project, "kind": KIND }));
        Self::of(&if own.is_null() {
            ask("default", json!({ "kind": KIND }))
        } else {
            own
        })
    }

    /// The program `name`: one beside its `node`, else one on the `PATH`.
    pub fn find(&self, name: &str) -> Option<PathBuf> {
        if name == "node" && self.program.is_some() {
            return self.program.clone();
        }
        let folder = self.program.as_deref().and_then(Path::parent);
        let beside = folder.map(|folder| within(&[name], [folder.to_path_buf()]));
        beside
            .and_then(|found| found.into_iter().next())
            .or_else(|| on_path(name))
    }

    /// `launch` with the `PATH` on which what it starts finds the same `node`, unless the
    /// configuration says its own.
    pub fn first(&self, mut launch: Value) -> Value {
        let path = self.program.as_deref();
        if let Some(path) = path.and_then(|node| path_with(node, &variable))
            && launch["env"]["PATH"].is_null()
        {
            launch["env"]["PATH"] = json!(path);
        }
        launch
    }
}

/// The project of a note of the toolchains plugin that says it uses another Node.js.
pub fn another(event: &Value) -> Option<PathBuf> {
    let data = &event["data"];
    let project = data["project"].as_str().filter(|_| data["kind"] == KIND)?;
    Some(project.into())
}

#[cfg(test)]
#[path = "node_test.rs"]
mod tests;
