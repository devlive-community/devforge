//! Explaining why plugins cannot be installed together, and what would fix it.
//!
//! A [`Conflict`] names the plugin no version of which fits, every requirement on it with who
//! made it, why each available version was rejected and concrete ways out. [`Conflict::lines`]
//! turns it into translatable code + params lines for the UI; [`Conflict::render`] gives plain
//! English for the CLI and logs.

use std::fmt::Write as _;

use devforge_base::{Error, PluginId};
use semver::{Version, VersionReq};
use serde::{Deserialize, Serialize};

use crate::resolve::{Environment, Rejection, Requirement, RequirementSource, Universe};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Suggestion {
    /// Update the IDE to a platform version in `range`.
    UpgradePlatform { range: VersionReq },
    /// Choose another version of a plugin whose requirement causes the conflict.
    UseVersion { id: PluginId, version: Version },
    /// Release a pin that keeps a plugin at an unsuitable version.
    Unpin { id: PluginId },
    /// Uninstall a plugin that is incompatible.
    Remove { id: PluginId },
    /// No version of the plugin is known to any repository.
    NotAvailable { id: PluginId },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conflict {
    pub plugin: PluginId,
    pub requirements: Vec<Requirement>,
    pub rejected: Vec<(Version, Rejection)>,
    pub suggestions: Vec<Suggestion>,
}

impl Conflict {
    pub(crate) fn new(
        plugin: PluginId,
        requirements: Vec<Requirement>,
        rejected: Vec<(Version, Rejection)>,
        universe: &Universe,
        environment: &Environment,
    ) -> Self {
        let mut suggestions = Vec::new();
        if universe.versions(&plugin).is_empty() {
            suggestions.push(Suggestion::NotAvailable { id: plugin.clone() });
        }
        // A newer platform helps when some version fits every requirement but the platform.
        let platform_blocked = rejected
            .iter()
            .find_map(|(version, rejection)| match rejection {
                Rejection::Platform { required, .. }
                    if requirements.iter().all(|r| r.range.matches(version)) =>
                {
                    Some(required.clone())
                }
                _ => None,
            });
        if let Some(range) = platform_blocked {
            suggestions.push(Suggestion::UpgradePlatform { range });
        }
        for requirement in &requirements {
            match &requirement.source {
                RequirementSource::Pin => suggestions.push(Suggestion::Unpin {
                    id: requirement.id.clone(),
                }),
                RequirementSource::Plugin { id, version } => {
                    // Another version of the requiring plugin whose own requirement on the
                    // conflicting plugin some available version satisfies.
                    let alternative = universe.versions(id).iter().find(|candidate| {
                        &candidate.version != version
                            && candidate.dependencies.get(&plugin).is_none_or(|range| {
                                universe.versions(&plugin).iter().any(|target| {
                                    range.matches(&target.version)
                                        && target
                                            .platform
                                            .as_ref()
                                            .is_none_or(|p| p.matches(&environment.platform))
                                })
                            })
                    });
                    if let Some(alternative) = alternative {
                        let suggestion = Suggestion::UseVersion {
                            id: id.clone(),
                            version: alternative.version.clone(),
                        };
                        if !suggestions.contains(&suggestion) {
                            suggestions.push(suggestion);
                        }
                    }
                }
                RequirementSource::User => {}
            }
        }
        for (_, rejection) in &rejected {
            if let Rejection::IncompatibleWith { id, .. }
            | Rejection::DeclaredIncompatibleBy { id, .. } = rejection
            {
                let suggestion = Suggestion::Remove { id: id.clone() };
                if !suggestions.contains(&suggestion) {
                    suggestions.push(suggestion);
                }
            }
        }
        Self {
            plugin,
            requirements,
            rejected,
            suggestions,
        }
    }

    /// Translatable lines: what is required, why versions were rejected, what would help.
    pub fn lines(&self) -> Vec<Error> {
        let plugin = self.plugin.as_str();
        let mut lines = Vec::new();
        for requirement in &self.requirements {
            let line = match &requirement.source {
                RequirementSource::User => Error::new("resolver.explain.required-by-user"),
                RequirementSource::Pin => Error::new("resolver.explain.pinned"),
                RequirementSource::Plugin { id, version } => {
                    Error::new("resolver.explain.required-by")
                        .with("by", id.as_str())
                        .with("byVersion", version.to_string())
                }
            };
            lines.push(
                line.with("plugin", plugin)
                    .with("range", requirement.range.to_string()),
            );
        }
        if self.rejected.is_empty() {
            lines.push(Error::new("resolver.explain.no-versions").with("plugin", plugin));
        }
        for (version, rejection) in &self.rejected {
            let line = match rejection {
                Rejection::OutsideRange { range, .. } => {
                    Error::new("resolver.explain.outside-range").with("range", range.to_string())
                }
                Rejection::Platform { required, actual } => Error::new("resolver.explain.platform")
                    .with("required", required.to_string())
                    .with("actual", actual.to_string()),
                Rejection::ApiMissing { api, required } => {
                    Error::new("resolver.explain.api-missing")
                        .with("api", &**api)
                        .with("required", required.to_string())
                }
                Rejection::ApiVersion {
                    api,
                    required,
                    actual,
                } => Error::new("resolver.explain.api-version")
                    .with("api", &**api)
                    .with("required", required.to_string())
                    .with("actual", actual.to_string()),
                Rejection::IncompatibleWith { id, version } => {
                    Error::new("resolver.explain.incompatible-with")
                        .with("other", id.as_str())
                        .with("otherVersion", version.to_string())
                }
                Rejection::DeclaredIncompatibleBy { id, version } => {
                    Error::new("resolver.explain.declared-incompatible-by")
                        .with("other", id.as_str())
                        .with("otherVersion", version.to_string())
                }
            };
            lines.push(
                line.with("plugin", plugin)
                    .with("version", version.to_string()),
            );
        }
        for suggestion in &self.suggestions {
            lines.push(match suggestion {
                Suggestion::UpgradePlatform { range } => {
                    Error::new("resolver.suggest.upgrade-platform").with("range", range.to_string())
                }
                Suggestion::UseVersion { id, version } => {
                    Error::new("resolver.suggest.use-version")
                        .with("plugin", id.as_str())
                        .with("version", version.to_string())
                }
                Suggestion::Unpin { id } => {
                    Error::new("resolver.suggest.unpin").with("plugin", id.as_str())
                }
                Suggestion::Remove { id } => {
                    Error::new("resolver.suggest.remove").with("plugin", id.as_str())
                }
                Suggestion::NotAvailable { id } => {
                    Error::new("resolver.suggest.not-available").with("plugin", id.as_str())
                }
            });
        }
        lines
    }

    /// Plain English, for the CLI and logs.
    pub fn render(&self) -> String {
        let mut out = format!("cannot find a version of {} that fits:\n", self.plugin);
        for requirement in &self.requirements {
            let by = match &requirement.source {
                RequirementSource::User => "you".to_string(),
                RequirementSource::Pin => "a pin".to_string(),
                RequirementSource::Plugin { id, version } => format!("{id} {version}"),
            };
            let _ = writeln!(out, "  - {by} requires {}", requirement.range);
        }
        if self.rejected.is_empty() {
            let _ = writeln!(out, "  - no versions of {} are available", self.plugin);
        }
        for (version, rejection) in &self.rejected {
            let why = match rejection {
                Rejection::OutsideRange { range, .. } => format!("outside {range}"),
                Rejection::Platform { required, actual } => {
                    format!("needs platform {required}, this IDE is {actual}")
                }
                Rejection::ApiMissing { api, required } => {
                    format!("needs {api} {required}, which is not provided")
                }
                Rejection::ApiVersion {
                    api,
                    required,
                    actual,
                } => {
                    format!("needs {api} {required}, this IDE provides {actual}")
                }
                Rejection::IncompatibleWith { id, version } => {
                    format!("is incompatible with {id} {version}")
                }
                Rejection::DeclaredIncompatibleBy { id, version } => {
                    format!("is declared incompatible by {id} {version}")
                }
            };
            let _ = writeln!(out, "  - {version} {why}");
        }
        if !self.suggestions.is_empty() {
            out.push_str("possible fixes:\n");
        }
        for (index, suggestion) in self.suggestions.iter().enumerate() {
            let text = match suggestion {
                Suggestion::UpgradePlatform { range } => {
                    format!("update the IDE to a version matching {range}")
                }
                Suggestion::UseVersion { id, version } => format!("use {id} {version}"),
                Suggestion::Unpin { id } => format!("unpin {id}"),
                Suggestion::Remove { id } => format!("uninstall {id}"),
                Suggestion::NotAvailable { id } => format!("add a repository that provides {id}"),
            };
            let _ = writeln!(out, "  {}. {text}", index + 1);
        }
        out
    }
}

#[cfg(test)]
#[path = "explain_test.rs"]
mod tests;
