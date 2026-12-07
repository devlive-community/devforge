//! Whether a plugin can be unloaded, loaded or updated without a restart.
//!
//! A change applies at once only when every plugin it touches can follow it at runtime: the
//! plugin itself, the active plugins that require it, and the plugins that contribute to the
//! extension points it declares (they lose those contributions). Each of them must
//!
//! 1. run as `wasm` or `process`, or carry no code (packs, language packs);
//! 2. not opt out with `dynamic = false`;
//! 3. contribute only to extension points that accept changes at runtime.
//!
//! Leaks found while the plugin's scope is disposed are a runtime matter: the unload then ends
//! in `PendingRestart` instead.

use std::collections::{BTreeMap, BTreeSet};

use devforge_base::{Error, PluginId, Result};
use devforge_ext::ExtensionRegistry;
use devforge_plugin_manifest::{DynamicMode, Manifest, Runtime};

use crate::contributions::{ACTIONS_POINT, SETTINGS_POINT};
use crate::registry::{PluginRecord, PluginRegistry};
use crate::state::PluginState;

/// The outcome of [`check_dynamic`].
#[derive(Debug, Clone, PartialEq)]
pub enum DynamicCheck {
    /// The change applies at once. `cascade` lists the other plugins that are unloaded and
    /// reloaded with it.
    Dynamic { cascade: BTreeSet<PluginId> },
    /// The change applies at the next start. Each reason is a translatable error naming the
    /// plugin it concerns; `cascade` is what would have been affected.
    RestartRequired {
        reasons: Vec<Error>,
        cascade: BTreeSet<PluginId>,
    },
}

impl DynamicCheck {
    pub fn is_dynamic(&self) -> bool {
        matches!(self, Self::Dynamic { .. })
    }

    pub fn cascade(&self) -> &BTreeSet<PluginId> {
        match self {
            Self::Dynamic { cascade } | Self::RestartRequired { cascade, .. } => cascade,
        }
    }
}

/// Checks a change of the registered plugin `id`.
pub fn check_dynamic(
    plugins: &PluginRegistry,
    extensions: &ExtensionRegistry,
    id: &PluginId,
) -> Result<DynamicCheck> {
    let records: BTreeMap<PluginId, PluginRecord> = plugins
        .list()
        .into_iter()
        .map(|record| (record.id().clone(), record))
        .collect();
    let root = records
        .get(id)
        .ok_or_else(|| Error::new("plugin.not-found").with("plugin", id.as_str()))?;
    Ok(check_manifest(&records, extensions, &root.manifest))
}

/// Checks installing or updating to `manifest`, which need not be registered yet. Plugins that
/// depend on it or contribute to its points are taken from the registry.
pub fn check_dynamic_manifest(
    plugins: &PluginRegistry,
    extensions: &ExtensionRegistry,
    manifest: &Manifest,
) -> DynamicCheck {
    let records: BTreeMap<PluginId, PluginRecord> = plugins
        .list()
        .into_iter()
        .map(|record| (record.id().clone(), record))
        .collect();
    check_manifest(&records, extensions, manifest)
}

fn check_manifest(
    records: &BTreeMap<PluginId, PluginRecord>,
    extensions: &ExtensionRegistry,
    manifest: &Manifest,
) -> DynamicCheck {
    let root = manifest.id().clone();
    let affected = affected(records, extensions, manifest);
    let mut reasons = own_reasons(extensions, manifest);
    for plugin in &affected {
        if let Some(record) = records.get(plugin) {
            reasons.extend(
                own_reasons(extensions, &record.manifest)
                    .into_iter()
                    .map(|reason| reason.with("via", root.as_str())),
            );
        }
    }
    if reasons.is_empty() {
        DynamicCheck::Dynamic { cascade: affected }
    } else {
        DynamicCheck::RestartRequired {
            reasons,
            cascade: affected,
        }
    }
}

/// Every other plugin the change reaches, transitively: active plugins requiring an affected
/// plugin, and plugins with live contributions to a point an affected plugin declares.
fn affected(
    records: &BTreeMap<PluginId, PluginRecord>,
    extensions: &ExtensionRegistry,
    manifest: &Manifest,
) -> BTreeSet<PluginId> {
    let root = manifest.id().clone();
    let mut seen = BTreeSet::from([root.clone()]);
    let mut queue = vec![(root.clone(), declared_points(manifest))];
    while let Some((plugin, points)) = queue.pop() {
        let dependents = records.values().filter(|record| {
            record.state == PluginState::Active
                && record.manifest.dependencies.contains_key(&plugin)
        });
        let contributors = points.iter().flat_map(|point| {
            extensions
                .extensions(point)
                .iter()
                .map(|extension| extension.plugin.clone())
                .collect::<Vec<_>>()
        });
        let next: Vec<PluginId> = dependents
            .map(|record| record.id().clone())
            .chain(contributors)
            .filter(|other| {
                records
                    .get(other)
                    .is_some_and(|record| record.state.contributes())
            })
            .collect();
        for other in next {
            if seen.insert(other.clone()) {
                let points = records
                    .get(&other)
                    .map(|record| declared_points(&record.manifest))
                    .unwrap_or_default();
                queue.push((other, points));
            }
        }
    }
    seen.remove(&root);
    seen
}

fn declared_points(manifest: &Manifest) -> Vec<String> {
    manifest
        .extension_points
        .iter()
        .map(|decl| manifest.extension_point_id(decl))
        .collect()
}

/// Why `manifest` alone needs a restart.
fn own_reasons(extensions: &ExtensionRegistry, manifest: &Manifest) -> Vec<Error> {
    let plugin = manifest.id().as_str();
    let mut reasons = Vec::new();
    if manifest.plugin.dynamic == DynamicMode::RestartRequired {
        reasons.push(Error::new("plugin.dynamic.opted-out").with("plugin", plugin));
    }
    if manifest.plugin.runtime == Some(Runtime::Native) {
        reasons.push(Error::new("plugin.dynamic.native-runtime").with("plugin", plugin));
    }
    let own: BTreeSet<String> = declared_points(manifest).into_iter().collect();
    let mut points: BTreeSet<&str> = manifest.extensions.keys().map(String::as_str).collect();
    if !manifest.actions.is_empty() {
        points.insert(ACTIONS_POINT);
    }
    if manifest.settings.is_some() {
        points.insert(SETTINGS_POINT);
    }
    for point in points {
        if own.contains(point) {
            continue;
        }
        // A point nobody declares holds none of this plugin's contributions.
        let fixed = extensions
            .descriptor(point)
            .is_some_and(|descriptor| !descriptor.dynamic);
        if fixed {
            reasons.push(
                Error::new("plugin.dynamic.point-not-dynamic")
                    .with("plugin", plugin)
                    .with("point", point),
            );
        }
    }
    reasons
}

#[cfg(test)]
#[path = "dynamic_test.rs"]
mod tests;
