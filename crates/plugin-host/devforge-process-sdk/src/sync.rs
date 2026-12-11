//! Locks for a plugin's state, which say when they are held while the plugin asks the IDE, and
//! one-at-a-time work by key.
//!
//! A call that holds a lock while it waits for the IDE blocks every other call needing that
//! lock, and deadlocks when the IDE needs the plugin to answer first. In debug builds, asking the
//! IDE ([`Host::request`](crate::Host::request) and what is built on it) while the calling
//! thread holds a [`PluginMutex`] or [`PluginRwLock`] panics, so tests find it.

use std::cell::Cell;
use std::collections::HashSet;
use std::hash::Hash;
use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::pool::Blocked;

thread_local! {
    /// The plugin locks the calling thread holds.
    static HELD: Cell<usize> = const { Cell::new(0) };
}

/// Whether the calling thread holds a [`PluginMutex`] or [`PluginRwLock`].
pub(crate) fn holding() -> bool {
    HELD.with(Cell::get) > 0
}

/// Counts one held lock until dropped.
#[derive(Debug)]
struct Held;

impl Held {
    fn take() -> Self {
        HELD.with(|held| held.set(held.get() + 1));
        Self
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        HELD.with(|held| held.set(held.get() - 1));
    }
}

/// A mutex for the plugin's state. A panic while it was held does not make it unusable: the
/// next call gets the data as the panic left it.
#[derive(Debug, Default)]
pub struct PluginMutex<T>(Mutex<T>);

impl<T> PluginMutex<T> {
    pub const fn new(value: T) -> Self {
        Self(Mutex::new(value))
    }

    /// Waits for the lock. Do not ask the IDE until the guard is dropped.
    pub fn lock(&self) -> PluginMutexGuard<'_, T> {
        let guard = self.0.lock().unwrap_or_else(|p| p.into_inner());
        PluginMutexGuard {
            _held: Held::take(),
            guard,
        }
    }

    pub fn into_inner(self) -> T {
        self.0.into_inner().unwrap_or_else(|p| p.into_inner())
    }
}

/// The data of a locked [`PluginMutex`].
#[derive(Debug)]
pub struct PluginMutexGuard<'a, T> {
    _held: Held,
    guard: MutexGuard<'a, T>,
}

impl<T> Deref for PluginMutexGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for PluginMutexGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

/// A reader-writer lock for state the plugin reads more often than it changes; poisoning is
/// ignored as for [`PluginMutex`].
#[derive(Debug, Default)]
pub struct PluginRwLock<T>(RwLock<T>);

impl<T> PluginRwLock<T> {
    pub const fn new(value: T) -> Self {
        Self(RwLock::new(value))
    }

    /// Waits until nobody writes. Do not ask the IDE until the guard is dropped.
    pub fn read(&self) -> PluginReadGuard<'_, T> {
        let guard = self.0.read().unwrap_or_else(|p| p.into_inner());
        PluginReadGuard {
            _held: Held::take(),
            guard,
        }
    }

    /// Waits until nobody reads or writes. Do not ask the IDE until the guard is dropped.
    pub fn write(&self) -> PluginWriteGuard<'_, T> {
        let guard = self.0.write().unwrap_or_else(|p| p.into_inner());
        PluginWriteGuard {
            _held: Held::take(),
            guard,
        }
    }

    pub fn into_inner(self) -> T {
        self.0.into_inner().unwrap_or_else(|p| p.into_inner())
    }
}

/// The data of a [`PluginRwLock`] being read.
#[derive(Debug)]
pub struct PluginReadGuard<'a, T> {
    _held: Held,
    guard: RwLockReadGuard<'a, T>,
}

impl<T> Deref for PluginReadGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

/// The data of a [`PluginRwLock`] being written.
#[derive(Debug)]
pub struct PluginWriteGuard<'a, T> {
    _held: Held,
    guard: RwLockWriteGuard<'a, T>,
}

impl<T> Deref for PluginWriteGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> DerefMut for PluginWriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

#[derive(Debug)]
struct Keys<K> {
    busy: Mutex<HashSet<K>>,
    freed: Condvar,
}

impl<K> Keys<K> {
    fn busy(&self) -> MutexGuard<'_, HashSet<K>> {
        self.busy.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Work done one at a time for each key, such as importing a project: work for the same key
/// waits its turn (or is skipped, with [`Serial::try_claim`]), work for other keys goes on at
/// the same time. Cheap to clone; clones share the turns.
#[derive(Debug)]
pub struct Serial<K> {
    keys: Arc<Keys<K>>,
}

impl<K> Clone for Serial<K> {
    fn clone(&self) -> Self {
        Self {
            keys: Arc::clone(&self.keys),
        }
    }
}

impl<K: Eq + Hash + Clone> Default for Serial<K> {
    fn default() -> Self {
        Self::new()
    }
}

impl<K: Eq + Hash + Clone> Serial<K> {
    pub fn new() -> Self {
        Self {
            keys: Arc::new(Keys {
                busy: Mutex::new(HashSet::new()),
                freed: Condvar::new(),
            }),
        }
    }

    /// Waits for `key`'s turn; it lasts until the [`Turn`] is dropped, which may be on another
    /// thread. Waiting here does not hold the plugin's other calls up.
    pub fn claim(&self, key: K) -> Turn<K> {
        let mut busy = self.keys.busy();
        if busy.contains(&key) {
            let _blocked = Blocked::begin();
            while busy.contains(&key) {
                busy = self
                    .keys
                    .freed
                    .wait(busy)
                    .unwrap_or_else(|p| p.into_inner());
            }
        }
        busy.insert(key.clone());
        self.turn(key)
    }

    /// `key`'s turn, unless something has it now.
    pub fn try_claim(&self, key: K) -> Option<Turn<K>> {
        self.keys.busy().insert(key.clone()).then(|| self.turn(key))
    }

    /// Runs `work` in `key`'s turn.
    pub fn run<R>(&self, key: K, work: impl FnOnce() -> R) -> R {
        let _turn = self.claim(key);
        work()
    }

    /// Whether something has `key`'s turn now.
    pub fn is_busy(&self, key: &K) -> bool {
        self.keys.busy().contains(key)
    }

    fn turn(&self, key: K) -> Turn<K> {
        Turn {
            keys: Arc::clone(&self.keys),
            key,
        }
    }
}

/// A key's turn in a [`Serial`], until dropped.
#[derive(Debug)]
pub struct Turn<K: Eq + Hash> {
    keys: Arc<Keys<K>>,
    key: K,
}

impl<K: Eq + Hash> Turn<K> {
    pub fn key(&self) -> &K {
        &self.key
    }
}

impl<K: Eq + Hash> Drop for Turn<K> {
    fn drop(&mut self) {
        self.keys.busy().remove(&self.key);
        self.keys.freed.notify_all();
    }
}

#[cfg(test)]
#[path = "sync_test.rs"]
mod tests;
