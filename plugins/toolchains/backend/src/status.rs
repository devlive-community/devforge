//! What a project uses of one kind at the moment, for the status bar.

use std::path::Path;

use devforge_base::Result;
use serde::Serialize;
use serde_json::Value;

use crate::model::{Toolchain, ToolchainId, ToolchainKind};
use crate::project::{self, Providers};
use crate::registry::{Entry, Registry};

/// A kind there is a provider of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kind {
    pub kind: ToolchainKind,
    /// The files it is for, as its providers name them.
    pub files: Vec<String>,
    /// Whether the project has such files.
    pub own: bool,
}

/// Why it is this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// The user chose it for the project.
    Chosen,
    /// The project's files ask for it.
    Project,
    /// The plugin of the language finds it by itself.
    Found,
    /// It is the default of its kind.
    Default,
}

/// What is used of a kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Used {
    /// None for one that is not among the known ones.
    pub id: Option<ToolchainId>,
    pub version: String,
    pub reason: Reason,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    pub used: Option<Used>,
    /// Every toolchain of the kind.
    pub toolchains: Vec<Entry>,
}

/// Every kind: first those `project` has to do with, a language before a build tool, which is
/// known by whole names only.
pub fn kinds(providers: &dyn Providers, project: &Path) -> Result<Vec<Kind>> {
    let own = project::kinds(providers, project)?;
    let mut kinds: Vec<Kind> = Vec::new();
    for provider in providers.list()? {
        match kinds.iter_mut().find(|known| known.kind == provider.kind) {
            Some(known) => known.files.extend(provider.files),
            None => kinds.push(Kind {
                own: own.contains(&provider.kind),
                kind: provider.kind,
                files: provider.files,
            }),
        }
    }
    kinds.sort_by_key(|known| {
        let place = own.iter().position(|kind| *kind == known.kind);
        let language = known.files.iter().any(|file| file.starts_with('*'));
        (place.is_none(), !language, place, known.kind.clone())
    });
    Ok(kinds)
}

/// What `project` uses of `kind`: what was chosen or is asked for, else what its provider says it
/// takes by itself (`own`, a version, in the answer of `requirements`), else the default.
pub fn status(
    registry: &Registry,
    providers: &dyn Providers,
    project: &Path,
    kind: &ToolchainKind,
) -> Result<Status> {
    let key = project.display().to_string();
    let known = |toolchain: Toolchain, reason| Used {
        version: toolchain.version.to_string(),
        id: Some(toolchain.id),
        reason,
    };
    let toolchains = registry.list(Some(kind))?;
    let used = if let Some(chosen) = project::chosen(registry, &key, kind)? {
        Some(known(chosen, Reason::Chosen))
    } else if let Some(bound) = project::bound(registry, &key, kind)? {
        Some(known(bound, Reason::Project))
    } else if let Some(version) = own(providers, project, kind) {
        let mut same = toolchains
            .iter()
            .filter(|entry| entry.toolchain.version.to_string() == version);
        let default = same.clone().find(|entry| entry.default);
        Some(Used {
            id: default
                .or_else(|| same.next())
                .map(|entry| entry.toolchain.id.clone()),
            reason: match default {
                Some(_) => Reason::Default,
                None => Reason::Found,
            },
            version,
        })
    } else {
        registry
            .default_of(kind)?
            .map(|default| known(default, Reason::Default))
    };
    Ok(Status { used, toolchains })
}

fn own(providers: &dyn Providers, project: &Path, kind: &ToolchainKind) -> Option<String> {
    let all = providers.list().ok()?;
    all.iter()
        .filter(|provider| provider.kind == *kind)
        .find_map(|provider| {
            let answer = providers.requirements(provider, project).ok()?;
            answer.get("own").and_then(Value::as_str).map(String::from)
        })
}

#[cfg(test)]
#[path = "status_test.rs"]
mod tests;
