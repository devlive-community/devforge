//! Services: lazily created singletons per container level (application, project).
//!
//! A plugin registers a factory under a type; the instance is created on first request and
//! dropped when the container's scope or the registering plugin's scope is disposed, whichever
//! comes first. A project container falls back to its application container, so a project-level
//! registration overrides an application-level one. Creation cycles on one thread are reported
//! as `service.cycle` instead of deadlocking.

use std::any::{Any, TypeId, type_name};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use devforge_base::{Error, PluginId, Result};

use crate::scope::Scope;

type Instance = Arc<dyn Any + Send + Sync>;
type Factory = Arc<dyn Fn(&Arc<ServiceContainer>) -> Result<Instance> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceDescriptor {
    pub type_name: &'static str,
    pub plugin: PluginId,
    pub created: bool,
}

struct Slot {
    plugin: PluginId,
    type_name: &'static str,
    factory: Factory,
    instance: Arc<OnceLock<Instance>>,
    /// Serializes creation so a factory runs at most once.
    creating: Arc<Mutex<()>>,
}

thread_local! {
    /// Services being created on this thread: (container address, type, type name).
    static CREATING: RefCell<Vec<(usize, TypeId, &'static str)>> = const { RefCell::new(Vec::new()) };
}

/// Pops the creation stack even when a factory fails or panics.
struct CreatingGuard;

impl Drop for CreatingGuard {
    fn drop(&mut self) {
        CREATING.with(|stack| stack.borrow_mut().pop());
    }
}

pub struct ServiceContainer {
    name: String,
    scope: Arc<Scope>,
    parent: Option<Arc<ServiceContainer>>,
    slots: Mutex<HashMap<TypeId, Slot>>,
}

impl fmt::Debug for ServiceContainer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceContainer")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl ServiceContainer {
    /// A container whose services live until `scope` is disposed.
    pub fn new(name: &str, scope: Arc<Scope>, parent: Option<Arc<Self>>) -> Arc<Self> {
        let container = Arc::new(Self {
            name: name.to_string(),
            scope,
            parent,
            slots: Mutex::new(HashMap::new()),
        });
        let weak = Arc::downgrade(&container);
        container.scope.on_dispose("services", move || {
            if let Some(container) = weak.upgrade() {
                // Drop instances outside the lock: their destructors may use other services.
                let slots = std::mem::take(&mut *container.lock());
                drop(slots);
            }
        });
        container
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<TypeId, Slot>> {
        self.slots
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    fn address(&self) -> usize {
        std::ptr::from_ref(self) as usize
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Registers the factory of `T` on behalf of `plugin`; the registration ends when
    /// `plugin_scope` is disposed.
    pub fn register<T, F>(
        self: &Arc<Self>,
        plugin: &PluginId,
        plugin_scope: &Scope,
        factory: F,
    ) -> Result<()>
    where
        T: Any + Send + Sync,
        F: Fn(&Arc<ServiceContainer>) -> Result<T> + Send + Sync + 'static,
    {
        if self.scope.is_disposed() {
            return Err(Error::new("service.container.disposed").with("container", &*self.name));
        }
        let id = TypeId::of::<T>();
        {
            let mut slots = self.lock();
            if let Some(existing) = slots.get(&id) {
                return Err(Error::new("service.duplicate")
                    .with("service", type_name::<T>())
                    .with("owner", existing.plugin.as_str())
                    .with("plugin", plugin.as_str()));
            }
            slots.insert(
                id,
                Slot {
                    plugin: plugin.clone(),
                    type_name: type_name::<T>(),
                    factory: Arc::new(move |container| {
                        factory(container).map(|value| Arc::new(value) as Instance)
                    }),
                    instance: Arc::new(OnceLock::new()),
                    creating: Arc::new(Mutex::new(())),
                },
            );
        }
        let weak = Arc::downgrade(self);
        plugin_scope.on_dispose(type_name::<T>(), move || {
            if let Some(container) = weak.upgrade() {
                let slot = container.lock().remove(&id);
                drop(slot);
            }
        });
        Ok(())
    }

    /// The service of type `T`, created on first use. Looks in parent containers when this one
    /// has no registration.
    pub fn get<T: Any + Send + Sync>(self: &Arc<Self>) -> Result<Arc<T>> {
        let id = TypeId::of::<T>();
        let found = {
            let slots = self.lock();
            slots.get(&id).map(|slot| {
                (
                    Arc::clone(&slot.factory),
                    Arc::clone(&slot.instance),
                    Arc::clone(&slot.creating),
                    slot.type_name,
                )
            })
        };
        let Some((factory, instance, creating, name)) = found else {
            return match &self.parent {
                Some(parent) => parent.get::<T>(),
                None => Err(Error::new("service.not-registered").with("service", type_name::<T>())),
            };
        };
        if let Some(existing) = instance.get() {
            return downcast(existing, name);
        }
        let key = (self.address(), id);
        let cycle = CREATING.with(|stack| {
            let stack = stack.borrow();
            stack
                .iter()
                .position(|(container, ty, _)| (*container, *ty) == key)
                .map(|start| {
                    stack[start..]
                        .iter()
                        .map(|(_, _, name)| *name)
                        .chain(std::iter::once(name))
                        .collect::<Vec<_>>()
                })
        });
        if let Some(chain) = cycle {
            return Err(Error::new("service.cycle").with("services", chain));
        }
        let _serial = creating.lock().unwrap_or_else(|poison| poison.into_inner());
        if let Some(existing) = instance.get() {
            return downcast(existing, name);
        }
        CREATING.with(|stack| stack.borrow_mut().push((key.0, key.1, name)));
        let created = {
            let _guard = CreatingGuard;
            factory(self).map_err(|cause| {
                Error::new("service.creation-failed")
                    .with("service", name)
                    .caused_by(cause)
            })?
        };
        let stored = instance.get_or_init(|| created);
        downcast(stored, name)
    }

    pub fn descriptors(&self) -> Vec<ServiceDescriptor> {
        let mut list: Vec<_> = self
            .lock()
            .values()
            .map(|slot| ServiceDescriptor {
                type_name: slot.type_name,
                plugin: slot.plugin.clone(),
                created: slot.instance.get().is_some(),
            })
            .collect();
        list.sort_by_key(|descriptor| descriptor.type_name);
        list
    }
}

fn downcast<T: Any + Send + Sync>(instance: &Instance, name: &'static str) -> Result<Arc<T>> {
    Arc::clone(instance)
        .downcast::<T>()
        .map_err(|_| Error::new("service.type-mismatch").with("service", name))
}

#[cfg(test)]
#[path = "services_test.rs"]
mod tests;
