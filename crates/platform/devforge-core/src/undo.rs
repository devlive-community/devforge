//! Undo and redo across documents.
//!
//! Actions are recorded per document and grouped: everything recorded between
//! [`UndoManager::begin_group`] and the matching [`UndoManager::end_group`] is undone as one step
//! (nested groups fold into the outermost one). A group touching several documents, such as a
//! rename refactoring, is *global*: it can only be undone or redone while it is the newest group
//! of every document it touched, otherwise `undo.blocked` names the conflicting document.
//! Consecutive single actions with the same merge key (typing) fold into one group.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};

use devforge_base::{Error, Result};

/// A reversible change.
pub trait UndoableAction: Send + Sync {
    fn undo(&self) -> Result<()>;
    fn redo(&self) -> Result<()>;
}

/// Groups kept per document.
const DEFAULT_DEPTH: usize = 300;

struct Group {
    name: String,
    documents: BTreeSet<String>,
    actions: Vec<Arc<dyn UndoableAction>>,
    merge_key: Option<String>,
}

#[derive(Default)]
struct State {
    groups: HashMap<u64, Group>,
    undo: HashMap<String, Vec<u64>>,
    redo: HashMap<String, Vec<u64>>,
    open: Option<(u64, usize)>,
    next_id: u64,
}

impl State {
    fn new_group(&mut self, name: &str, merge_key: Option<String>) -> u64 {
        self.next_id += 1;
        self.groups.insert(
            self.next_id,
            Group {
                name: name.to_string(),
                documents: BTreeSet::new(),
                actions: Vec::new(),
                merge_key,
            },
        );
        self.next_id
    }

    fn top(stacks: &HashMap<String, Vec<u64>>, document: &str) -> Option<u64> {
        stacks.get(document).and_then(|stack| stack.last().copied())
    }

    fn forget_unreferenced(&mut self) {
        let referenced: BTreeSet<u64> = self
            .undo
            .values()
            .chain(self.redo.values())
            .flatten()
            .copied()
            .chain(self.open.map(|(id, _)| id))
            .collect();
        self.groups.retain(|id, _| referenced.contains(id));
    }
}

pub struct UndoManager {
    state: Mutex<State>,
    depth: usize,
}

impl fmt::Debug for UndoManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UndoManager").finish_non_exhaustive()
    }
}

impl Default for UndoManager {
    fn default() -> Self {
        Self::with_depth(DEFAULT_DEPTH)
    }
}

impl UndoManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_depth(depth: usize) -> Self {
        Self {
            state: Mutex::new(State::default()),
            depth: depth.max(1),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Starts a group, or nests into the open one.
    pub fn begin_group(&self, name: &str) {
        let mut state = self.lock();
        match &mut state.open {
            Some((_, depth)) => *depth += 1,
            None => {
                let id = state.new_group(name, None);
                state.open = Some((id, 1));
            }
        }
    }

    /// Closes the innermost group; the outermost close publishes it.
    pub fn end_group(&self) {
        let mut state = self.lock();
        let Some((id, depth)) = state.open else {
            return;
        };
        if depth > 1 {
            state.open = Some((id, depth - 1));
            return;
        }
        state.open = None;
        let empty = state.groups.get(&id).is_none_or(|g| g.actions.is_empty());
        if empty {
            state.groups.remove(&id);
        }
    }

    /// Records an action that has already been applied to `document`.
    pub fn record(&self, document: &str, merge_key: Option<&str>, action: Arc<dyn UndoableAction>) {
        let mut state = self.lock();
        let id = match state.open {
            Some((id, _)) => id,
            None => {
                let mergeable = merge_key.and_then(|key| {
                    let top = State::top(&state.undo, document)?;
                    let group = state.groups.get(&top)?;
                    (group.merge_key.as_deref() == Some(key) && group.documents.len() == 1)
                        .then_some(top)
                });
                mergeable.unwrap_or_else(|| state.new_group("", merge_key.map(String::from)))
            }
        };
        let newly_touched = state.groups.get_mut(&id).is_some_and(|group| {
            group.actions.push(action);
            group.documents.insert(document.to_string())
        });
        if newly_touched {
            let depth = self.depth;
            let stack = state.undo.entry(document.to_string()).or_default();
            stack.push(id);
            if stack.len() > depth {
                stack.remove(0);
            }
        }
        state.redo.remove(document);
        state.forget_unreferenced();
    }

    pub fn can_undo(&self, document: &str) -> bool {
        State::top(&self.lock().undo, document).is_some()
    }

    pub fn can_redo(&self, document: &str) -> bool {
        State::top(&self.lock().redo, document).is_some()
    }

    /// Name of the group the next undo in `document` would revert.
    pub fn undo_name(&self, document: &str) -> Option<String> {
        let state = self.lock();
        State::top(&state.undo, document)
            .and_then(|id| state.groups.get(&id))
            .map(|group| group.name.clone())
    }

    pub fn undo(&self, document: &str) -> Result<()> {
        self.step(document, true)
    }

    pub fn redo(&self, document: &str) -> Result<()> {
        self.step(document, false)
    }

    fn step(&self, document: &str, undo: bool) -> Result<()> {
        let (id, actions, documents) = {
            let state = self.lock();
            if state.open.is_some() {
                return Err(Error::new("undo.group-open"));
            }
            let stacks = if undo { &state.undo } else { &state.redo };
            let id = State::top(stacks, document).ok_or_else(|| {
                Error::new(if undo {
                    "undo.nothing-to-undo"
                } else {
                    "undo.nothing-to-redo"
                })
                .with("document", document)
            })?;
            let group = state
                .groups
                .get(&id)
                .ok_or_else(|| Error::new("undo.nothing-to-undo").with("document", document))?;
            if let Some(blocked) = group
                .documents
                .iter()
                .find(|other| State::top(stacks, other) != Some(id))
            {
                return Err(Error::new("undo.blocked")
                    .with("document", document)
                    .with("conflict", &**blocked)
                    .with("group", &*group.name));
            }
            (id, group.actions.clone(), group.documents.clone())
        };
        // Run outside the lock: actions may record follow-up state elsewhere.
        let outcome = if undo {
            actions.iter().rev().try_for_each(|action| action.undo())
        } else {
            actions.iter().try_for_each(|action| action.redo())
        };
        let mut state = self.lock();
        if let Err(cause) = outcome {
            // The documents are in an unknown state: drop their history rather than corrupt it.
            for doc in &documents {
                state.undo.remove(doc);
                state.redo.remove(doc);
            }
            state.forget_unreferenced();
            return Err(Error::new("undo.failed")
                .with("document", document)
                .caused_by(cause));
        }
        let state = &mut *state;
        let (from, to) = if undo {
            (&mut state.undo, &mut state.redo)
        } else {
            (&mut state.redo, &mut state.undo)
        };
        for doc in &documents {
            if let Some(stack) = from.get_mut(doc) {
                stack.pop();
            }
            to.entry(doc.clone()).or_default().push(id);
        }
        if let Some(group) = state.groups.get_mut(&id) {
            // A reverted typing run must not absorb new typing.
            group.merge_key = None;
        }
        Ok(())
    }

    /// Forgets the history of a closed document.
    pub fn clear(&self, document: &str) {
        let mut state = self.lock();
        state.undo.remove(document);
        state.redo.remove(document);
        state.forget_unreferenced();
    }
}

#[cfg(test)]
#[path = "undo_test.rs"]
mod tests;
