//! Lifetimes of everything a plugin creates.
//!
//! Every registration (extension, service, subscription, command, task) adds a cleanup action
//! to the scope that owns it. Disposing a scope runs its children first, then its own actions
//! in reverse registration order, so later registrations that depend on earlier ones are torn
//! down first. A panicking action is reported and does not stop the rest. After disposal,
//! objects handed to [`Scope::track`] must be gone; [`DisposeReport::leaks`] names those that
//! are still alive (usually a reference held by another plugin or a stray thread).

use std::any::Any;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use devforge_base::CancellationToken;

type Action = Box<dyn FnOnce() + Send>;

struct Tracked {
    label: String,
    object: Weak<dyn Any + Send + Sync>,
}

#[derive(Default)]
struct Inner {
    disposed: bool,
    actions: Vec<(String, Action)>,
    children: Vec<Arc<Scope>>,
    tracked: Vec<Tracked>,
}

/// Outcome of a disposal.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DisposeReport {
    /// Labels of actions that panicked, prefixed with the scope path.
    pub failures: Vec<String>,
    /// Labels of tracked objects still alive after disposal.
    pub leaks: Vec<String>,
}

impl DisposeReport {
    pub fn is_clean(&self) -> bool {
        self.failures.is_empty() && self.leaks.is_empty()
    }
}

pub struct Scope {
    /// Slash-separated path from the root, e.g. `app/com.example.sample/project-1`.
    path: String,
    token: CancellationToken,
    inner: Mutex<Inner>,
}

impl fmt::Debug for Scope {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Scope")
            .field("path", &self.path)
            .field("disposed", &self.is_disposed())
            .finish_non_exhaustive()
    }
}

impl Scope {
    pub fn root(name: &str) -> Arc<Self> {
        Arc::new(Self {
            path: name.to_string(),
            token: CancellationToken::new(),
            inner: Mutex::new(Inner::default()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    /// Cancelled when the scope is disposed; background work of the scope should observe it.
    pub fn token(&self) -> &CancellationToken {
        &self.token
    }

    pub fn is_disposed(&self) -> bool {
        self.lock().disposed
    }

    /// A child disposed together with (and before) this scope. A child of a disposed scope is
    /// created already disposed.
    pub fn child(&self, name: &str) -> Arc<Self> {
        let child = Arc::new(Self {
            path: format!("{}/{name}", self.path),
            token: self.token.child(),
            inner: Mutex::new(Inner::default()),
        });
        let mut inner = self.lock();
        if inner.disposed {
            child.lock().disposed = true;
        } else {
            inner.children.retain(|existing| !existing.is_disposed());
            inner.children.push(Arc::clone(&child));
        }
        child
    }

    /// Adds a cleanup action. On a disposed scope the action runs immediately and `false` is
    /// returned, so late registrations never outlive their owner.
    pub fn on_dispose(&self, label: &str, action: impl FnOnce() + Send + 'static) -> bool {
        let mut inner = self.lock();
        if inner.disposed {
            drop(inner);
            if run(&self.path, label, Box::new(action)).is_some() {
                tracing::warn!(scope = %self.path, label, "late cleanup action panicked");
            }
            return false;
        }
        inner.actions.push((label.to_string(), Box::new(action)));
        true
    }

    /// Records an object that must be freed once the scope is disposed.
    pub fn track<T: Any + Send + Sync>(&self, label: &str, object: &Arc<T>) {
        let object: Arc<dyn Any + Send + Sync> = Arc::clone(object) as _;
        let weak = Arc::downgrade(&object);
        self.lock().tracked.push(Tracked {
            label: label.to_string(),
            object: weak,
        });
    }

    /// Disposes children, then runs the actions in reverse order. Idempotent: later calls
    /// return an empty report.
    pub fn dispose(&self) -> DisposeReport {
        self.dispose_within(Duration::ZERO)
    }

    /// [`dispose`](Self::dispose), giving what still uses a tracked object `grace` to be done
    /// with it, such as a call on another thread that is about to return.
    pub fn dispose_within(&self, grace: Duration) -> DisposeReport {
        let (children, actions, tracked) = {
            let mut inner = self.lock();
            if inner.disposed {
                return DisposeReport::default();
            }
            inner.disposed = true;
            (
                std::mem::take(&mut inner.children),
                std::mem::take(&mut inner.actions),
                std::mem::take(&mut inner.tracked),
            )
        };
        self.token.cancel();
        let mut report = DisposeReport::default();
        for child in children.iter().rev() {
            let child_report = child.dispose_within(grace);
            report.failures.extend(child_report.failures);
            report.leaks.extend(child_report.leaks);
        }
        for (label, action) in actions.into_iter().rev() {
            if let Some(failure) = run(&self.path, &label, action) {
                report.failures.push(failure);
            }
        }
        let deadline = Instant::now() + grace;
        while tracked.iter().any(|t| t.object.strong_count() > 0) && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        report.leaks.extend(
            tracked
                .iter()
                .filter(|tracked| tracked.object.strong_count() > 0)
                .map(|tracked| format!("{}: {}", self.path, tracked.label)),
        );
        if !report.is_clean() {
            tracing::warn!(scope = %self.path, ?report, "scope disposed with problems");
        }
        report
    }
}

/// Runs one action, returning a failure label when it panicked.
fn run(path: &str, label: &str, action: Action) -> Option<String> {
    catch_unwind(AssertUnwindSafe(action))
        .is_err()
        .then(|| format!("{path}: {label}"))
}

#[cfg(test)]
#[path = "scope_test.rs"]
mod tests;
