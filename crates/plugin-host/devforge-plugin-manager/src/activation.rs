//! Activation events: when a plugin's code is instantiated. Until one of its events fires, a
//! plugin only exists through its declarative contributions.

use std::collections::{BTreeMap, BTreeSet};

use devforge_base::PluginId;
use devforge_plugin_manifest::{ActivationEvent, Manifest};

/// Something that happened in the IDE and may activate plugins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    Startup,
    Command(String),
    View(String),
    Language(String),
    FileType(String),
    /// A plugin was activated.
    PluginActivated(PluginId),
    /// A file exists in an open project, relative to its root with `/` separators.
    WorkspaceFile(String),
}

/// Activation events of every loaded plugin, queried when something happens.
#[derive(Debug, Clone, Default)]
pub struct ActivationIndex {
    events: BTreeMap<PluginId, Vec<ActivationEvent>>,
}

impl ActivationIndex {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a plugin's events; unparsable events were already reported by the validator and
    /// are ignored here.
    pub fn add(&mut self, manifest: &Manifest) {
        let events = manifest
            .activation
            .on
            .iter()
            .filter_map(|text| ActivationEvent::parse(text))
            .collect();
        self.events.insert(manifest.id().clone(), events);
    }

    pub fn remove(&mut self, id: &PluginId) {
        self.events.remove(id);
    }

    /// Plugins with code but no activation event activate only when one of their extensions
    /// is first used.
    pub fn is_lazy(&self, id: &PluginId) -> bool {
        self.events.get(id).is_some_and(Vec::is_empty)
    }

    /// Plugins that `trigger` activates, in id order.
    pub fn matching(&self, trigger: &Trigger) -> BTreeSet<PluginId> {
        self.events
            .iter()
            .filter(|(_, events)| events.iter().any(|event| fires(event, trigger)))
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// Workspace patterns still waiting for a match, to drive a one-time project scan.
    pub fn workspace_patterns(&self) -> BTreeMap<PluginId, Vec<String>> {
        self.events
            .iter()
            .filter_map(|(id, events)| {
                let patterns: Vec<String> = events
                    .iter()
                    .filter_map(|event| match event {
                        ActivationEvent::WorkspaceContains(glob) => Some(glob.clone()),
                        _ => None,
                    })
                    .collect();
                (!patterns.is_empty()).then(|| (id.clone(), patterns))
            })
            .collect()
    }
}

fn fires(event: &ActivationEvent, trigger: &Trigger) -> bool {
    match (event, trigger) {
        (ActivationEvent::Startup, Trigger::Startup) => true,
        (ActivationEvent::Command(pattern), Trigger::Command(command)) => {
            match pattern.strip_suffix('*') {
                Some(prefix) => command.starts_with(prefix),
                None => pattern == command,
            }
        }
        (ActivationEvent::View(a), Trigger::View(b))
        | (ActivationEvent::Language(a), Trigger::Language(b))
        | (ActivationEvent::FileType(a), Trigger::FileType(b)) => a == b,
        (ActivationEvent::Plugin(a), Trigger::PluginActivated(b)) => a == b.as_str(),
        (ActivationEvent::WorkspaceContains(glob), Trigger::WorkspaceFile(path)) => {
            glob_matches(glob, path)
        }
        _ => false,
    }
}

/// Matches `/`-separated `path` against `glob`: `**` spans directories, `*` and `?` stay
/// within one segment.
pub fn glob_matches(glob: &str, path: &str) -> bool {
    let pattern: Vec<&str> = glob.split('/').collect();
    let segments: Vec<&str> = path.split('/').collect();
    match_segments(&pattern, &segments)
}

fn match_segments(pattern: &[&str], path: &[&str]) -> bool {
    match pattern.split_first() {
        None => path.is_empty(),
        Some((&"**", rest)) => (0..=path.len()).any(|skip| match_segments(rest, &path[skip..])),
        Some((first, rest)) => path.split_first().is_some_and(|(segment, tail)| {
            match_segment(first.as_bytes(), segment.as_bytes()) && match_segments(rest, tail)
        }),
    }
}

fn match_segment(pattern: &[u8], text: &[u8]) -> bool {
    // Iterative wildcard matching with a single backtrack point.
    let (mut p, mut t) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while t < text.len() {
        if p < pattern.len() && (pattern[p] == b'?' || pattern[p] == text[t]) {
            p += 1;
            t += 1;
        } else if p < pattern.len() && pattern[p] == b'*' {
            star = Some((p, t));
            p += 1;
        } else if let Some((star_p, star_t)) = star {
            p = star_p + 1;
            t = star_t + 1;
            star = Some((star_p, star_t + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

#[cfg(test)]
#[path = "activation_test.rs"]
mod tests;
