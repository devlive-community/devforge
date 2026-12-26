//! The classes of JDKs and jars, each read once for all models that see them: a project's
//! model is made anew several times while its build is read, and projects share libraries.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::SystemTime;

use devforge_java_resolve::{ClassSet, add_jar, add_jdk};

/// Most jars read at once.
const READERS: usize = 4;

/// A JDK or jar as it was when read: one written anew is another.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    path: PathBuf,
    changed: Option<(SystemTime, u64)>,
}

type Slot = Arc<OnceLock<Arc<ClassSet>>>;

#[derive(Debug, Default)]
pub struct Libraries {
    read: Mutex<HashMap<Key, Slot>>,
    /// How many were read, for the tests.
    pub(crate) reads: AtomicUsize,
}

impl Libraries {
    /// The classes `read` adds for `path`; who asks while they are read waits for them. What
    /// cannot be read has none.
    fn get(
        &self,
        path: &Path,
        stamp: &Path,
        read: fn(&mut ClassSet, &Path) -> Result<(), String>,
    ) -> Arc<ClassSet> {
        let changed = std::fs::metadata(stamp)
            .ok()
            .and_then(|m| Some((m.modified().ok()?, m.len())));
        let key = Key {
            path: path.to_path_buf(),
            changed,
        };
        let slot = {
            let mut all = self.read.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(all.entry(key).or_default())
        };
        Arc::clone(slot.get_or_init(|| {
            self.reads.fetch_add(1, Ordering::Relaxed);
            let mut classes = ClassSet::new();
            if let Err(error) = read(&mut classes, path) {
                eprintln!("devforge-java: classes were not read: {error}");
            }
            Arc::new(classes)
        }))
    }

    /// The classes of the JDK at `jdk` and of `jars`, the last jar's counting where several
    /// have one, with what they were put together from; `None` as soon as `current` says they
    /// are no longer wanted. What was read by then is kept for who asks next.
    pub fn classes(
        &self,
        jdk: Option<&Path>,
        jars: &[PathBuf],
        current: &(dyn Fn() -> bool + Sync),
    ) -> Option<(ClassSet, Vec<Arc<ClassSet>>)> {
        let next = AtomicUsize::new(0);
        let found: Vec<OnceLock<Arc<ClassSet>>> = jars.iter().map(|_| OnceLock::new()).collect();
        let mut parts = Vec::with_capacity(jars.len() + 1);
        std::thread::scope(|scope| {
            for _ in 0..READERS.min(jars.len()) {
                scope.spawn(|| {
                    while current() {
                        let at = next.fetch_add(1, Ordering::Relaxed);
                        let Some(jar) = jars.get(at) else {
                            break;
                        };
                        let _ = found[at].set(self.get(jar, jar, add_jar));
                    }
                });
            }
            if let Some(home) = jdk {
                parts.push(self.get(home, &home.join("release"), add_jdk));
            }
        });
        for slot in found {
            parts.push(slot.into_inner()?);
        }
        let mut whole = ClassSet::new();
        for part in &parts {
            if !current() {
                return None;
            }
            whole.add_set(part);
        }
        Some((whole, parts))
    }

    /// Forgets what no model holds.
    pub fn prune(&self) {
        self.read
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, slot| {
                // One not read yet, or held by its reader, is wanted.
                Arc::strong_count(slot) > 1
                    || slot
                        .get()
                        .is_none_or(|classes| Arc::strong_count(classes) > 1)
            });
    }
}
