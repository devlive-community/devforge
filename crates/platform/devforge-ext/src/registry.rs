//! The extension registry.

use std::any::Any;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use devforge_base::{Error, PluginId, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::order::{Order, resolve};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtensionPointDescriptor {
    /// Full name: `<owner plugin id>.<name>`.
    pub id: String,
    pub owner: PluginId,
    /// Extensions may be added and removed while the application runs. Otherwise they are only
    /// accepted before [`ExtensionRegistry::freeze_static`] and changes need a restart.
    pub dynamic: bool,
    /// Extensions may be plain manifest data.
    pub declarative: bool,
}

/// The payload of an extension.
#[derive(Clone)]
pub enum ExtensionValue {
    /// Manifest data, interpreted by the point's owner.
    Declared(Value),
    /// A live object; readers downcast it to the type the point documents.
    Instance(Arc<dyn Any + Send + Sync>),
}

impl fmt::Debug for ExtensionValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Declared(value) => f.debug_tuple("Declared").field(value).finish(),
            Self::Instance(_) => f.write_str("Instance(..)"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Extension {
    pub plugin: PluginId,
    /// Optional id, unique within the point, used as an ordering anchor.
    pub id: Option<String>,
    pub order: Order,
    pub value: ExtensionValue,
}

impl Extension {
    pub fn declared(plugin: PluginId, value: Value) -> Self {
        Self {
            plugin,
            id: None,
            order: Order::Any,
            value: ExtensionValue::Declared(value),
        }
    }

    pub fn instance<T: Any + Send + Sync>(plugin: PluginId, value: T) -> Self {
        Self {
            plugin,
            id: None,
            order: Order::Any,
            value: ExtensionValue::Instance(Arc::new(value)),
        }
    }

    #[must_use]
    pub fn with_id(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    #[must_use]
    pub fn with_order(mut self, order: Order) -> Self {
        self.order = order;
        self
    }

    pub fn declared_value(&self) -> Option<&Value> {
        match &self.value {
            ExtensionValue::Declared(value) => Some(value),
            ExtensionValue::Instance(_) => None,
        }
    }

    pub fn instance_of<T: Any + Send + Sync>(&self) -> Option<Arc<T>> {
        match &self.value {
            ExtensionValue::Instance(value) => Arc::clone(value).downcast::<T>().ok(),
            ExtensionValue::Declared(_) => None,
        }
    }
}

/// What a write changed, for listeners and caches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistryChange {
    pub declared: Vec<String>,
    pub removed_points: Vec<String>,
    /// Points whose extension list changed.
    pub changed_points: Vec<String>,
}

#[derive(Debug)]
struct Point {
    descriptor: ExtensionPointDescriptor,
    /// Registration order.
    registered: Vec<Extension>,
    /// Ordered snapshot handed to readers.
    snapshot: Arc<[Extension]>,
    generation: u64,
}

impl Point {
    fn republish(&mut self) {
        let keys: Vec<_> = self
            .registered
            .iter()
            .map(|ext| (ext.id.as_deref(), &ext.order))
            .collect();
        self.snapshot = resolve(&keys)
            .into_iter()
            .map(|index| self.registered[index].clone())
            .collect();
        self.generation += 1;
    }
}

#[derive(Debug, Default)]
struct State {
    points: BTreeMap<String, Point>,
    /// Extensions waiting for a point that is not declared yet (plugins load in any order).
    pending: BTreeMap<String, Vec<Extension>>,
    frozen: bool,
}

#[derive(Debug, Default)]
pub struct ExtensionRegistry {
    state: RwLock<State>,
}

impl ExtensionRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.state
            .read()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.state
            .write()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Declares a point. Extensions registered for it earlier are attached now.
    pub fn declare(&self, descriptor: ExtensionPointDescriptor) -> Result<RegistryChange> {
        let prefix = format!("{}.", descriptor.owner);
        if !descriptor.id.starts_with(&prefix) || descriptor.id.len() == prefix.len() {
            return Err(Error::new("ext.point.invalid-id")
                .with("point", &*descriptor.id)
                .with("owner", descriptor.owner.as_str()));
        }
        let mut state = self.write();
        if state.points.contains_key(&descriptor.id) {
            return Err(Error::new("ext.point.duplicate").with("point", &*descriptor.id));
        }
        let id = descriptor.id.clone();
        let registered = state.pending.remove(&id).unwrap_or_default();
        let mut point = Point {
            descriptor,
            registered,
            snapshot: Arc::from(Vec::new()),
            generation: 0,
        };
        point.republish();
        let changed = !point.registered.is_empty();
        state.points.insert(id.clone(), point);
        Ok(RegistryChange {
            declared: vec![id.clone()],
            removed_points: Vec::new(),
            changed_points: if changed { vec![id] } else { Vec::new() },
        })
    }

    /// Registers an extension. Before the point is declared it is held back and attached on
    /// declaration.
    pub fn register(&self, point: &str, extension: Extension) -> Result<RegistryChange> {
        let mut state = self.write();
        let frozen = state.frozen;
        let Some(target) = state.points.get_mut(point) else {
            state
                .pending
                .entry(point.to_string())
                .or_default()
                .push(extension);
            return Ok(RegistryChange::default());
        };
        if frozen && !target.descriptor.dynamic {
            return Err(Error::new("ext.point.not-dynamic").with("point", point));
        }
        if matches!(extension.value, ExtensionValue::Declared(_)) && !target.descriptor.declarative
        {
            return Err(Error::new("ext.point.not-declarative").with("point", point));
        }
        if let Some(id) = &extension.id
            && target
                .registered
                .iter()
                .any(|ext| ext.id.as_ref() == Some(id))
        {
            return Err(Error::new("ext.extension.duplicate-id")
                .with("point", point)
                .with("id", &**id));
        }
        target.registered.push(extension);
        target.republish();
        Ok(RegistryChange {
            changed_points: vec![point.to_string()],
            ..RegistryChange::default()
        })
    }

    /// From now on static points reject new extensions and removals; called once startup has
    /// loaded every plugin.
    pub fn freeze_static(&self) {
        self.write().frozen = true;
    }

    /// Whether `plugin` can be unloaded without a restart: it declares no point and contributes
    /// to no static point.
    pub fn can_unload(&self, plugin: &PluginId) -> bool {
        let state = self.read();
        state.points.values().all(|point| {
            &point.descriptor.owner != plugin
                && (point.descriptor.dynamic
                    || point.registered.iter().all(|ext| &ext.plugin != plugin))
        })
    }

    /// Removes the points declared by `plugin` (with all their extensions) and every extension
    /// it contributed elsewhere.
    pub fn unregister_plugin(&self, plugin: &PluginId) -> RegistryChange {
        let mut state = self.write();
        let mut change = RegistryChange::default();
        let owned: Vec<String> = state
            .points
            .iter()
            .filter(|(_, point)| &point.descriptor.owner == plugin)
            .map(|(id, _)| id.clone())
            .collect();
        for id in owned {
            if let Some(point) = state.points.remove(&id) {
                // Other plugins' extensions wait for the point to come back.
                let survivors: Vec<_> = point
                    .registered
                    .into_iter()
                    .filter(|ext| &ext.plugin != plugin)
                    .collect();
                if !survivors.is_empty() {
                    state.pending.insert(id.clone(), survivors);
                }
                change.removed_points.push(id);
            }
        }
        for (id, point) in &mut state.points {
            let before = point.registered.len();
            point.registered.retain(|ext| &ext.plugin != plugin);
            if point.registered.len() != before {
                point.republish();
                change.changed_points.push(id.clone());
            }
        }
        for waiting in state.pending.values_mut() {
            waiting.retain(|ext| &ext.plugin != plugin);
        }
        state.pending.retain(|_, waiting| !waiting.is_empty());
        change
    }

    /// Removes the extensions `plugin` contributed to `point` with this `id` (or without an id
    /// when `id` is `None`). Returns whether anything was removed.
    pub fn unregister_extension(&self, point: &str, plugin: &PluginId, id: Option<&str>) -> bool {
        let matches = |ext: &Extension| &ext.plugin == plugin && ext.id.as_deref() == id;
        let mut state = self.write();
        if let Some(target) = state.points.get_mut(point) {
            let before = target.registered.len();
            target.registered.retain(|ext| !matches(ext));
            if target.registered.len() != before {
                target.republish();
                return true;
            }
            return false;
        }
        let Some(waiting) = state.pending.get_mut(point) else {
            return false;
        };
        let before = waiting.len();
        waiting.retain(|ext| !matches(ext));
        let removed = waiting.len() != before;
        if waiting.is_empty() {
            state.pending.remove(point);
        }
        removed
    }

    pub fn descriptor(&self, point: &str) -> Option<ExtensionPointDescriptor> {
        self.read()
            .points
            .get(point)
            .map(|point| point.descriptor.clone())
    }

    pub fn points(&self) -> BTreeSet<String> {
        self.read().points.keys().cloned().collect()
    }

    /// The ordered extensions of `point`; empty when the point is not declared.
    pub fn extensions(&self, point: &str) -> Arc<[Extension]> {
        self.read().points.get(point).map_or_else(
            || Arc::from(Vec::new()),
            |point| Arc::clone(&point.snapshot),
        )
    }

    /// The live instances of type `T` registered to `point`, in order.
    pub fn instances<T: Any + Send + Sync>(&self, point: &str) -> Vec<Arc<T>> {
        self.extensions(point)
            .iter()
            .filter_map(Extension::instance_of::<T>)
            .collect()
    }

    /// Increases on every change of `point`, so callers can cache derived data.
    pub fn generation(&self, point: &str) -> u64 {
        self.read()
            .points
            .get(point)
            .map_or(0, |point| point.generation)
    }
}

#[cfg(test)]
#[path = "registry_test.rs"]
mod tests;
