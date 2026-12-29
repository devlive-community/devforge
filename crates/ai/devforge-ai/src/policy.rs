//! What may leave the machine, decided in layers: the built-in defaults, the user's settings, the
//! project's `.devforge/ai.toml` (committed with the code) and an organization's policy (read-only,
//! locking what it sets).
//!
//! Each layer can only narrow what the layers below allow — switching AI off, allowing fewer
//! providers, forbidding `@web`, lowering the agent's highest mode, confining its commands — so a project's file cannot
//! open up what the user closed. The hosts AI providers may reach (a private gateway) narrow the
//! same way. Models per role are preferences: the higher layer wins. The
//! commands the agent may run in a terminal are the user's, plus the project's when the
//! workspace is trusted; an organization's list replaces both.

use std::collections::{BTreeMap, BTreeSet};

use devforge_base::{Error, Result};
use serde::{Deserialize, Serialize};

use crate::provider::Route;

/// How far the agent may go on its own, from the most careful.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentMode {
    /// Answers questions with read-only tools.
    Ask,
    /// Reads and writes a plan, carried out once the user confirms it.
    Plan,
    /// Changes files and runs commands, each change set and command approved by the user.
    Edit,
    /// Applies changes on its own and runs allowed commands; offered by approval policy plugins.
    Auto,
}

/// How the commands the agent runs are confined, from the loosest.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Sandbox {
    /// Not at all.
    #[default]
    Off,
    /// They write only in the project.
    Project,
    /// Nor do they reach other computers than the hosts the user lists.
    Hosts,
    /// Nor any other computer.
    Offline,
}

/// How a command is confined, with the hosts it may reach ([`Sandbox::Hosts`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Confinement {
    pub level: Sandbox,
    /// Names as they are, and `*.name` for all below one.
    pub hosts: Vec<String>,
}

impl From<Sandbox> for Confinement {
    fn from(level: Sandbox) -> Self {
        Self {
            level,
            hosts: Vec::new(),
        }
    }
}

/// Where a layer comes from, from the lowest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    User,
    Project,
    Organization,
}

/// One layer as written: what it leaves out, it leaves to the others.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Layer {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// The providers allowed (`<plugin>.<id>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub providers: Option<Vec<String>>,
    /// The hosts AI provider plugins may reach, as network grants write them (`gw.corp.com`,
    /// `*.corp.com`): a private gateway every request must go through.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hosts: Option<Vec<String>>,
    /// Whether `@web` may fetch pages.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<bool>,
    /// Commands the agent may run without asking (a command line's start, as `git status`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terminal: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_mode: Option<AgentMode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<Sandbox>,
    /// The hosts commands may reach when they are confined to some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_hosts: Option<Vec<String>>,
    /// The model of each role (`chat`, `agent`…).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub roles: BTreeMap<String, Route>,
}

/// The policy in force.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Policy {
    pub enabled: bool,
    /// `None`: every installed provider.
    pub providers: Option<Vec<String>>,
    /// `None`: every host the provider plugins were granted.
    pub hosts: Option<Vec<String>>,
    pub web: bool,
    pub terminal: Vec<String>,
    pub agent_mode: AgentMode,
    /// `None`: nobody chose, see [`Policy::confined`].
    #[serde(default)]
    pub sandbox: Option<Sandbox>,
    /// `None`: no layer lists any.
    #[serde(default)]
    pub sandbox_hosts: Option<Vec<String>>,
    pub roles: BTreeMap<String, Route>,
    /// What the organization set, which the user cannot change.
    pub locked: BTreeSet<String>,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: true,
            providers: None,
            hosts: None,
            web: false,
            terminal: Vec::new(),
            agent_mode: AgentMode::Edit,
            sandbox: None,
            sandbox_hosts: None,
            roles: BTreeMap::new(),
            locked: BTreeSet::new(),
        }
    }
}

impl Policy {
    /// The policy of `layers` over the defaults; `trusted` says whether the project's terminal
    /// commands count.
    pub fn resolve(layers: &[(Source, Layer)], trusted: bool) -> Self {
        let mut policy = Self::default();
        let mut sorted: Vec<&(Source, Layer)> = layers.iter().collect();
        sorted.sort_by_key(|(source, _)| *source);
        for (source, layer) in sorted {
            let source = *source;
            // What an organization sets, the user cannot change.
            let mut set = |key: String| {
                if source == Source::Organization {
                    policy.locked.insert(key);
                }
            };
            if let Some(enabled) = layer.enabled {
                set("enabled".into());
                policy.enabled &= enabled;
            }
            if let Some(allowed) = &layer.providers {
                set("providers".into());
                policy.providers = Some(match policy.providers.take() {
                    None => allowed.clone(),
                    Some(before) => before.into_iter().filter(|p| allowed.contains(p)).collect(),
                });
            }
            if let Some(allowed) = &layer.hosts {
                set("hosts".into());
                policy.hosts = Some(match policy.hosts.take() {
                    None => allowed.clone(),
                    Some(before) => before.into_iter().filter(|h| allowed.contains(h)).collect(),
                });
            }
            if let Some(web) = layer.web {
                set("web".into());
                policy.web = if source == Source::User {
                    web
                } else {
                    policy.web && web
                };
            }
            if let Some(mode) = layer.agent_mode {
                set("agentMode".into());
                policy.agent_mode = if source == Source::User {
                    mode
                } else {
                    policy.agent_mode.min(mode)
                };
            }
            if let Some(sandbox) = layer.sandbox {
                set("sandbox".into());
                policy.sandbox = policy.sandbox.max(Some(sandbox));
            }
            if let Some(allowed) = &layer.sandbox_hosts {
                set("sandboxHosts".into());
                policy.sandbox_hosts = Some(match policy.sandbox_hosts.take() {
                    None => allowed.clone(),
                    Some(before) => before.into_iter().filter(|h| allowed.contains(h)).collect(),
                });
            }
            if let Some(commands) = &layer.terminal {
                set("terminal".into());
                match source {
                    Source::User => policy.terminal.extend(commands.iter().cloned()),
                    Source::Project if trusted => policy.terminal.extend(commands.iter().cloned()),
                    Source::Project => {}
                    Source::Organization => policy.terminal = commands.clone(),
                }
            }
            for (role, route) in &layer.roles {
                set(format!("roles.{role}"));
                policy.roles.insert(role.clone(), route.clone());
            }
        }
        policy.terminal.sort();
        policy.terminal.dedup();
        policy
    }

    /// How the commands of an agent in `mode` are confined where that `works`. Left to itself,
    /// an agent whose commands nobody looks at writes only in the project.
    pub fn confined(&self, mode: AgentMode, works: impl FnOnce() -> bool) -> Confinement {
        let level = match self.sandbox {
            Some(chosen) => chosen,
            None if mode == AgentMode::Auto && works() => Sandbox::Project,
            None => Sandbox::Off,
        };
        let hosts = match level {
            Sandbox::Hosts => self.sandbox_hosts.clone().unwrap_or_default(),
            _ => Vec::new(),
        };
        Confinement { level, hosts }
    }

    /// Whether requests may go to `provider`. Errors: `ai.disabled`, `ai.provider-not-allowed`
    /// (`provider`).
    pub fn allows(&self, provider: &str) -> Result<()> {
        if !self.enabled {
            return Err(Error::new("ai.disabled"));
        }
        match &self.providers {
            Some(allowed) if !allowed.iter().any(|p| p == provider) => {
                Err(Error::new("ai.provider-not-allowed").with("provider", provider))
            }
            _ => Ok(()),
        }
    }

    /// Whether the agent may run `command` without asking: a listed command, or one starting
    /// with a listed command and a space.
    pub fn allows_command(&self, command: &str) -> bool {
        let command = command.trim();
        self.terminal.iter().any(|allowed| {
            command == allowed
                || command
                    .strip_prefix(allowed.as_str())
                    .is_some_and(|rest| rest.starts_with(' '))
        })
    }
}

#[cfg(test)]
#[path = "policy_test.rs"]
mod tests;
