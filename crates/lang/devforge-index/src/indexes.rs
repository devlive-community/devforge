//! File-based indexes: each reads one file at a time and gives the keys it holds, each with a
//! value; files are independent, so they can be indexed in any order and in parallel. The
//! indexes of a project are kept together under one directory, one folder each.

use std::collections::HashSet;
use std::ops::ControlFlow;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use devforge_base::{Error, FileId, Result};

use crate::content_cache::{self, ContentCache};
use crate::file_index::{self, Entries, FileIndex, Options};
use crate::segment::SegmentHeader;

/// A file to index.
#[derive(Debug, Clone, Copy)]
pub struct IndexInput<'a> {
    pub file: FileId,
    pub path: &'a Path,
    pub content: &'a [u8],
}

/// How many indexes read a file, and how many took what they found in the same content before.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Indexed {
    pub read: usize,
    pub reused: usize,
}

/// What the indexes found in one file, to take into them.
#[derive(Debug)]
pub struct Computed {
    file: FileId,
    /// One for each index, in order.
    outcomes: Vec<Outcome>,
}

#[derive(Debug)]
enum Outcome {
    /// The index was not asked: it keeps what it holds.
    Keep,
    /// The index does not take the file.
    Forget,
    /// What it found before in the same content.
    Reused(Entries),
    /// What it found now, and the hash to keep it by.
    Read(Entries, Option<content_cache::ContentHash>),
}

/// An index's content cache, shared with what computes for it.
type SharedCache = Arc<RwLock<ContentCache>>;

/// Computes what the indexes find in files, apart from the indexes (see
/// [`FileIndexes::computer`]).
pub struct Computer {
    parts: Vec<(Arc<dyn FileIndexer>, SharedCache)>,
}

impl std::fmt::Debug for Computer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Computer")
            .field("indexes", &self.parts.len())
            .finish()
    }
}

impl Computer {
    /// Whether any index takes the file at `path`.
    pub fn accepts_any(&self, path: &Path) -> bool {
        self.accepts_any_of(path, None)
    }

    /// Whether any index of `only` (all when none) takes the file at `path`.
    pub fn accepts_any_of(&self, path: &Path, only: Option<&HashSet<String>>) -> bool {
        self.parts.iter().any(|(indexer, _)| {
            only.is_none_or(|ids| ids.contains(indexer.id())) && indexer.accepts(path)
        })
    }

    /// What every index finds in `input`; an index that read the same content before (in any
    /// file, or at the same path when it reads paths) takes what it found then.
    pub fn compute(&self, input: &IndexInput<'_>) -> Result<Computed> {
        self.compute_for(input, None)
    }

    /// [`Computer::compute`] with the indexes of `only` (all when none); the others keep what
    /// they hold of the file.
    pub fn compute_for(
        &self,
        input: &IndexInput<'_>,
        only: Option<&HashSet<String>>,
    ) -> Result<Computed> {
        let mut by_content = None;
        let mut by_path = None;
        let mut outcomes = Vec::with_capacity(self.parts.len());
        for (indexer, cache) in &self.parts {
            if only.is_some_and(|ids| !ids.contains(indexer.id())) {
                outcomes.push(Outcome::Keep);
                continue;
            }
            if !indexer.accepts(input.path) {
                outcomes.push(Outcome::Forget);
                continue;
            }
            if !indexer.cacheable() {
                outcomes.push(Outcome::Read(indexer.index(input), None));
                continue;
            }
            let hash = if indexer.reads_path() {
                *by_path.get_or_insert_with(|| {
                    let path = input.path.to_string_lossy();
                    let mut keyed = Vec::with_capacity(path.len() + 1 + input.content.len());
                    keyed.extend_from_slice(path.as_bytes());
                    keyed.push(0);
                    keyed.extend_from_slice(input.content);
                    content_cache::hash(&keyed)
                })
            } else {
                *by_content.get_or_insert_with(|| content_cache::hash(input.content))
            };
            let cached = file_index::read(cache).get(&hash)?;
            outcomes.push(match cached {
                Some(entries) => Outcome::Reused(entries),
                None => Outcome::Read(indexer.index(input), Some(hash)),
            });
        }
        Ok(Computed {
            file: input.file,
            outcomes,
        })
    }
}

/// What reads files for one index.
pub trait FileIndexer: Send + Sync {
    /// The index, such as `todo` or `java.classes`: lowercase letters, digits, `.`, `-`, `_`.
    fn id(&self) -> &str;

    /// The version of the keys and values it gives: a change starts the index over.
    fn version(&self) -> u32;

    /// Whether it reads the file at `path`.
    fn accepts(&self, path: &Path) -> bool {
        let _ = path;
        true
    }

    /// Whether what it gives depends on the file's path as well as its content. What it found
    /// is then reused only for the same content at the same path.
    fn reads_path(&self) -> bool {
        false
    }

    /// Whether what it found in a content is kept by the content's hash, to be taken again for
    /// the same content. An index that reads a file about as fast as its result is read back
    /// says no.
    fn cacheable(&self) -> bool {
        true
    }

    /// The keys `input` holds, each with its value.
    fn index(&self, input: &IndexInput<'_>) -> Entries;
}

/// The file-based indexes of a project.
pub struct FileIndexes {
    root: PathBuf,
    platform: String,
    options: Options,
    indexes: Vec<(Arc<dyn FileIndexer>, FileIndex)>,
}

impl std::fmt::Debug for FileIndexes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileIndexes")
            .field("root", &self.root)
            .field(
                "indexes",
                &self.indexes.iter().map(|(i, _)| i.id()).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl FileIndexes {
    /// The indexes stored under `root`, written by the platform of version `platform`.
    pub fn new(root: &Path, platform: &str, options: Options) -> Self {
        Self {
            root: root.to_path_buf(),
            platform: platform.to_string(),
            options,
            indexes: Vec::new(),
        }
    }

    /// Adds the index `indexer` reads, opening what is stored of it.
    pub fn add(&mut self, indexer: Arc<dyn FileIndexer>) -> Result<()> {
        let id = indexer.id().to_string();
        if !is_index_id(&id) {
            return Err(Error::new("index.id-invalid").with("id", id));
        }
        if self.indexes.iter().any(|(i, _)| i.id() == id) {
            return Err(Error::new("index.id-taken").with("id", id));
        }
        let header = SegmentHeader {
            index: id.clone(),
            index_version: indexer.version(),
            platform: self.platform.clone(),
        };
        let index = FileIndex::open(&self.root.join(&id), header, self.options)?;
        self.indexes.push((indexer, index));
        Ok(())
    }

    /// Takes the index `id` away, and with `delete` what is stored of it.
    pub fn remove(&mut self, id: &str, delete: bool) -> Result<()> {
        let Some(at) = self.indexes.iter().position(|(i, _)| i.id() == id) else {
            return Ok(());
        };
        drop(self.indexes.remove(at));
        if delete && is_index_id(id) {
            let dir = self.root.join(id);
            if dir.exists() {
                std::fs::remove_dir_all(&dir).map_err(|e| {
                    Error::new("index.io")
                        .with("path", dir.display().to_string())
                        .with("reason", e.to_string())
                })?;
            }
        }
        Ok(())
    }

    /// The ids of these indexes.
    pub fn ids(&self) -> Vec<String> {
        self.indexes
            .iter()
            .map(|(indexer, _)| indexer.id().to_string())
            .collect()
    }

    /// Whether the index `id` is among these.
    pub fn has(&self, id: &str) -> bool {
        self.indexes.iter().any(|(indexer, _)| indexer.id() == id)
    }

    /// The version of the index `id`, if it is among these.
    pub fn version(&self, id: &str) -> Option<u32> {
        self.indexes
            .iter()
            .find(|(indexer, _)| indexer.id() == id)
            .map(|(indexer, _)| indexer.version())
    }

    /// The indexes whose stored data was missing or unusable: every file must go through them.
    pub fn needing_full_build(&self) -> Vec<String> {
        self.indexes
            .iter()
            .filter(|(_, index)| index.needs_full_build())
            .map(|(indexer, _)| indexer.id().to_string())
            .collect()
    }

    /// Whether any index takes the file at `path`.
    pub fn accepts_any(&self, path: &Path) -> bool {
        self.indexes
            .iter()
            .any(|(indexer, _)| indexer.accepts(path))
    }

    /// Reads `input` with every index that takes its file; an index that no longer takes it
    /// forgets it. An index that read the same content before (in any file, or at the same
    /// path when it reads paths) takes what it found then.
    pub fn index_file(&mut self, input: &IndexInput<'_>) -> Result<Indexed> {
        let computed = self.compute(input)?;
        self.apply(computed)
    }

    /// What every index finds in `input`, without changing them: the part of
    /// [`FileIndexes::index_file`] that may run for several files at once.
    pub fn compute(&self, input: &IndexInput<'_>) -> Result<Computed> {
        self.computer().compute(input)
    }

    /// What computes for these indexes on other threads, while they take in what it computed
    /// before. What it computes fits these indexes as long as none is added or removed.
    pub fn computer(&self) -> Computer {
        Computer {
            parts: self
                .indexes
                .iter()
                .map(|(indexer, index)| (Arc::clone(indexer), Arc::clone(index.content())))
                .collect(),
        }
    }

    /// Takes what [`FileIndexes::compute`] found into the indexes.
    pub fn apply(&mut self, computed: Computed) -> Result<Indexed> {
        let mut done = Indexed::default();
        let file = computed.file;
        for ((_, index), outcome) in self.indexes.iter_mut().zip(computed.outcomes) {
            match outcome {
                Outcome::Keep => {}
                Outcome::Forget => {
                    if index.holds(file) {
                        index.put_removed(file);
                    }
                }
                Outcome::Reused(entries) => {
                    done.reused += 1;
                    index.put(file, entries);
                }
                Outcome::Read(entries, hash) => {
                    done.read += 1;
                    if let Some(hash) = hash {
                        index.remember(hash, &entries);
                    }
                    index.put(file, entries);
                }
            }
        }
        self.flush_where(FileIndex::is_full)?;
        Ok(done)
    }

    /// Forgets `file` in every index.
    pub fn remove_file(&mut self, file: FileId) -> Result<()> {
        for (_, index) in &mut self.indexes {
            index.put_removed(file);
        }
        self.flush_where(FileIndex::is_full)
    }

    /// Writes what changed in every index.
    pub fn flush(&mut self) -> Result<()> {
        self.flush_where(|_| true)
    }

    /// Writes the indexes `pick` picks, each on a thread of its own when there are several:
    /// writing a segment and merging segments is most of what indexing costs.
    fn flush_where(&mut self, pick: fn(&FileIndex) -> bool) -> Result<()> {
        let mut picked: Vec<&mut FileIndex> = self
            .indexes
            .iter_mut()
            .map(|(_, index)| index)
            .filter(|index| pick(index))
            .collect();
        if picked.len() <= 1 {
            return picked.iter_mut().try_for_each(|index| index.flush());
        }
        std::thread::scope(|scope| {
            let writers: Vec<_> = picked
                .into_iter()
                .map(|index| scope.spawn(move || index.flush()))
                .collect();
            writers.into_iter().try_for_each(|writer| {
                writer
                    .join()
                    .unwrap_or_else(|_| Err(Error::new("index.write-failed")))
            })
        })
    }

    /// The index `id`.
    pub fn index(&self, id: &str) -> Option<&FileIndex> {
        self.indexes
            .iter()
            .find(|(i, _)| i.id() == id)
            .map(|(_, index)| index)
    }

    /// The files whose content holds `key` in index `id`, each with its value.
    pub fn get(&self, id: &str, key: &[u8]) -> Result<Vec<(FileId, Vec<u8>)>> {
        self.require(id)?.get(key)
    }

    /// [`FileIndex::scan_prefix`] of index `id`.
    pub fn scan_prefix(
        &self,
        id: &str,
        prefix: &[u8],
        visit: impl FnMut(&[u8], Vec<(FileId, Vec<u8>)>) -> ControlFlow<()>,
    ) -> Result<()> {
        self.require(id)?.scan_prefix(prefix, visit)
    }

    fn require(&self, id: &str) -> Result<&FileIndex> {
        self.index(id)
            .ok_or_else(|| Error::new("index.unknown").with("id", id))
    }
}

fn is_index_id(id: &str) -> bool {
    !id.is_empty()
        && !id.starts_with('.')
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

#[cfg(test)]
#[path = "indexes_test.rs"]
mod tests;
