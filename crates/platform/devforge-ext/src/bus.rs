//! A typed, synchronous message bus.
//!
//! A [`Topic`] pairs a name with an event type, so publishers and subscribers agree on the
//! payload at compile time; a name reused with another type is rejected at runtime. Delivery
//! happens on the publishing thread, in subscription order, to the subscribers present when
//! publishing started. Handlers may publish or subscribe themselves. A panicking handler is
//! logged and skipped. Events published on a bus are also delivered to its child buses
//! (application → projects), never upwards.

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::fmt;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock, Weak};

use devforge_base::{Error, Result};

use crate::scope::Scope;

/// A named channel carrying events of type `E`.
pub struct Topic<E> {
    name: &'static str,
    _event: PhantomData<fn(E)>,
}

impl<E> Topic<E> {
    pub const fn new(name: &'static str) -> Self {
        Self {
            name,
            _event: PhantomData,
        }
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }
}

impl<E> fmt::Debug for Topic<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Topic({})", self.name)
    }
}

type Handler = Arc<dyn Fn(&dyn Any) + Send + Sync>;

#[derive(Clone)]
struct Subscriber {
    id: u64,
    label: String,
    handler: Handler,
}

struct Channel {
    event_type: TypeId,
    event_type_name: &'static str,
    subscribers: Arc<[Subscriber]>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PublishReport {
    pub delivered: usize,
    pub failed: usize,
}

pub struct MessageBus {
    name: String,
    channels: RwLock<HashMap<&'static str, Channel>>,
    children: Mutex<Vec<Weak<MessageBus>>>,
    next_id: AtomicU64,
}

impl fmt::Debug for MessageBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MessageBus")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl MessageBus {
    pub fn new(name: &str) -> Arc<Self> {
        Arc::new(Self {
            name: name.to_string(),
            channels: RwLock::new(HashMap::new()),
            children: Mutex::new(Vec::new()),
            next_id: AtomicU64::new(1),
        })
    }

    /// A bus receiving everything published on this one; it stops receiving when dropped.
    pub fn child(&self, name: &str) -> Arc<Self> {
        let child = Self::new(name);
        let mut children = self.children_lock();
        children.retain(|weak| weak.strong_count() > 0);
        children.push(Arc::downgrade(&child));
        child
    }

    fn children_lock(&self) -> MutexGuard<'_, Vec<Weak<MessageBus>>> {
        self.children
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Subscribes `handler` until `scope` is disposed.
    pub fn subscribe<E: Any + Send + Sync>(
        self: &Arc<Self>,
        topic: &Topic<E>,
        scope: &Scope,
        handler: impl Fn(&E) + Send + Sync + 'static,
    ) -> Result<()> {
        if scope.is_disposed() {
            return Err(Error::new("bus.scope.disposed").with("scope", scope.path()));
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let subscriber = Subscriber {
            id,
            label: scope.path().to_string(),
            handler: Arc::new(move |event: &dyn Any| {
                if let Some(event) = event.downcast_ref::<E>() {
                    handler(event);
                }
            }),
        };
        {
            let mut channels = self.channels.write().unwrap_or_else(|p| p.into_inner());
            let channel = channels.entry(topic.name).or_insert_with(|| Channel {
                event_type: TypeId::of::<E>(),
                event_type_name: type_name::<E>(),
                subscribers: Arc::from(Vec::new()),
            });
            check_type::<E>(topic.name, channel)?;
            let mut list = channel.subscribers.to_vec();
            list.push(subscriber);
            channel.subscribers = list.into();
        }
        let weak = Arc::downgrade(self);
        let name = topic.name;
        scope.on_dispose(name, move || {
            if let Some(bus) = weak.upgrade() {
                bus.unsubscribe(name, id);
            }
        });
        Ok(())
    }

    fn unsubscribe(&self, topic: &'static str, id: u64) {
        let mut channels = self.channels.write().unwrap_or_else(|p| p.into_inner());
        if let Some(channel) = channels.get_mut(topic) {
            let list: Vec<_> = channel
                .subscribers
                .iter()
                .filter(|subscriber| subscriber.id != id)
                .cloned()
                .collect();
            channel.subscribers = list.into();
        }
    }

    /// Delivers `event` to this bus's subscribers, then to child buses.
    pub fn publish<E: Any + Send + Sync>(
        &self,
        topic: &Topic<E>,
        event: &E,
    ) -> Result<PublishReport> {
        let subscribers = {
            let channels = self.channels.read().unwrap_or_else(|p| p.into_inner());
            match channels.get(topic.name) {
                Some(channel) => {
                    check_type::<E>(topic.name, channel)?;
                    Arc::clone(&channel.subscribers)
                }
                None => Arc::from(Vec::new()),
            }
        };
        let mut report = PublishReport::default();
        for subscriber in subscribers.iter() {
            let handler = &subscriber.handler;
            if catch_unwind(AssertUnwindSafe(|| handler(event))).is_ok() {
                report.delivered += 1;
            } else {
                report.failed += 1;
                tracing::warn!(
                    bus = %self.name,
                    topic = topic.name,
                    subscriber = %subscriber.label,
                    "message handler panicked"
                );
            }
        }
        let children: Vec<_> = self
            .children_lock()
            .iter()
            .filter_map(Weak::upgrade)
            .collect();
        for child in children {
            let child_report = child.publish(topic, event)?;
            report.delivered += child_report.delivered;
            report.failed += child_report.failed;
        }
        Ok(report)
    }

    pub fn subscriber_count<E>(&self, topic: &Topic<E>) -> usize {
        self.channels
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .get(topic.name)
            .map_or(0, |channel| channel.subscribers.len())
    }
}

fn check_type<E: Any>(topic: &str, channel: &Channel) -> Result<()> {
    if channel.event_type == TypeId::of::<E>() {
        Ok(())
    } else {
        Err(Error::new("bus.topic.type-mismatch")
            .with("topic", topic)
            .with("expected", channel.event_type_name)
            .with("actual", type_name::<E>()))
    }
}

#[cfg(test)]
#[path = "bus_test.rs"]
mod tests;
