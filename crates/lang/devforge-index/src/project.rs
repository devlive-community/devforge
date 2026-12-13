//! The indexes of one project and the work of keeping them up to date: which files changed
//! since they were indexed, in what order to index them, and whether the indexes are complete.
//!
//! A project's index folder holds `paths` (see [`crate::paths`]), `stamps` (the size and
//! modification time each file had when it was indexed: the magic `DFIDXSTM`, its version, a
//! `varint` count, then each id, nanoseconds and size as `varint`s, and the CRC-32 of all
//! before it) and a folder per index. Stamps are written after the indexes, so they never
//! claim more than the indexes hold.
//!
//! An index that starts over (new, of another version, or with unusable data) is built alone:
//! the files that did not change go through it and no other. While it is built its id stays in
//! `building` (one id a line), written before it reads any file, so that a build cut short
//! goes on at the next run.
//!
//! Files wait in three queues, [`Priority::Open`] first, then [`Priority::Project`], then
//! [`Priority::Library`]. While any file waits the indexes are incomplete ("dumb"): what
//! depends on them should say so or answer from what there is.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::UNIX_EPOCH;

use devforge_base::{Error, FileId, Result};

use crate::file_index::Options;
use crate::indexes::{Computed, Computer, FileIndexer, FileIndexes, IndexInput};
use crate::paths::{PATHS, PathIds};
use crate::segment::write_file;
use crate::varint::{self, Reader, corrupt};

const STAMPS: &str = "stamps";
const BUILDING: &str = "building";
const STAMPS_MAGIC: &[u8; 8] = b"DFIDXSTM";
const STAMPS_VERSION: u32 = 1;
/// Threads reading files at most.
const MAX_THREADS: usize = 8;
/// Larger files are indexed as empty.
pub const MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// How soon a file is indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Priority {
    /// Open in an editor.
    Open,
    /// The project's own files.
    Project,
    /// Libraries the project uses.
    Library,
}

/// What a file looked like when it was indexed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stamp {
    /// Nanoseconds since 1970.
    pub modified: u64,
    pub size: u64,
}

impl Stamp {
    /// The stamp of `metadata`.
    pub fn of(metadata: &fs::Metadata) -> Self {
        let modified = metadata
            .modified()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map_or(0, |since| {
                u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
            });
        Self {
            modified,
            size: metadata.len(),
        }
    }
}

/// How far the indexing is: of the files queued since the queues were last empty, how many
/// are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
}

/// The indexes of a project.
#[derive(Debug)]
pub struct ProjectIndex {
    dir: PathBuf,
    indexes: FileIndexes,
    paths: PathIds,
    stamps: HashMap<u32, Stamp>,
    stamps_changed: bool,
    queues: [VecDeque<u32>; 3],
    /// The files waiting, at the priority they wait at.
    waiting: HashMap<u32, Priority>,
    done: usize,
    /// Indexes that start over: the next sync queues every file for them.
    fresh: HashSet<String>,
    /// Indexes being built: the files of `partial` go through them alone.
    building: HashSet<String>,
    /// Waiting files that only the indexes being built need.
    partial: HashSet<u32>,
    building_changed: bool,
    /// Whether the files were compared with the stamps since opening.
    synced: bool,
}

impl ProjectIndex {
    /// The indexes `indexers` read, kept in `dir`. A folder whose ids cannot be read is
    /// emptied, and every index starts over.
    pub fn open(
        dir: &Path,
        platform: &str,
        options: Options,
        indexers: Vec<Arc<dyn FileIndexer>>,
    ) -> Result<Self> {
        fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
        let paths = match PathIds::open(&dir.join(PATHS)) {
            Ok(paths) => paths,
            Err(_) => {
                fs::remove_dir_all(dir).map_err(|e| io_error(dir, &e))?;
                fs::create_dir_all(dir).map_err(|e| io_error(dir, &e))?;
                PathIds::open(&dir.join(PATHS))?
            }
        };
        let mut indexes = FileIndexes::new(&dir.join("indexes"), platform, options);
        for indexer in indexers {
            indexes.add(indexer)?;
        }
        let stamps = read_stamps(&dir.join(STAMPS)).unwrap_or_default();
        let mut fresh: HashSet<String> = indexes.needing_full_build().into_iter().collect();
        match fs::read_to_string(dir.join(BUILDING)) {
            Ok(text) => fresh.extend(
                text.lines()
                    .filter(|id| indexes.has(id))
                    .map(str::to_string),
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            // Unreadable: any index may be cut short.
            Err(_) => fresh.extend(indexes.ids()),
        }
        Ok(Self {
            dir: dir.to_path_buf(),
            indexes,
            paths,
            stamps,
            stamps_changed: false,
            queues: Default::default(),
            waiting: HashMap::new(),
            done: 0,
            fresh,
            building: HashSet::new(),
            partial: HashSet::new(),
            building_changed: false,
            synced: false,
        })
    }

    /// Puts `indexer` in place of the index of the same id, whose data is deleted unless it
    /// has the same version (then nothing changes), or adds it. An index of another version
    /// starts over: the next sync queues every file.
    pub fn replace(&mut self, indexer: Arc<dyn FileIndexer>) -> Result<()> {
        let id = indexer.id().to_string();
        if self.indexes.version(&id) == Some(indexer.version()) {
            return Ok(());
        }
        self.indexes.remove(&id, true)?;
        self.indexes.add(indexer)?;
        if self.indexes.needing_full_build().contains(&id) {
            self.fresh.insert(id);
        }
        Ok(())
    }

    /// Takes the index `id` away and deletes what is stored of it.
    pub fn remove(&mut self, id: &str) -> Result<()> {
        self.indexes.remove(id, true)?;
        self.fresh.remove(id);
        if self.building.remove(id) {
            self.write_building()?;
        }
        Ok(())
    }

    pub fn indexes(&self) -> &FileIndexes {
        &self.indexes
    }

    /// The id of the file at `path` in these indexes, if it has one.
    pub fn file_id(&self, path: &Path) -> Option<FileId> {
        self.paths.get(path)
    }

    /// The path of `file`.
    pub fn path(&self, file: FileId) -> Option<&Path> {
        self.paths.path(file)
    }

    /// Whether the indexes are incomplete: the files were not compared with what was indexed
    /// yet, or some wait to be indexed.
    pub fn is_dumb(&self) -> bool {
        !self.synced || !self.waiting.is_empty()
    }

    pub fn progress(&self) -> Progress {
        Progress {
            done: self.done,
            total: self.done + self.waiting.len(),
        }
    }

    /// Takes the project's files as they are now (path, stamp, priority): those changed since
    /// they were indexed, or all when an index starts over, are queued; those gone are
    /// forgotten.
    pub fn sync(
        &mut self,
        files: impl IntoIterator<Item = (PathBuf, Stamp, Priority)>,
    ) -> Result<()> {
        let fresh = !self.fresh.is_empty();
        if fresh {
            self.building.extend(std::mem::take(&mut self.fresh));
            // Before any file goes through them, so that a build cut short goes on.
            self.write_building()?;
        }
        let mut seen = HashSet::new();
        for (path, stamp, priority) in files {
            let id = self.paths.intern(&path);
            seen.insert(id.raw());
            if self.stamps.get(&id.raw()) != Some(&stamp) {
                self.queue(id.raw(), priority, true);
            } else if fresh {
                self.queue(id.raw(), priority, false);
            }
        }
        let gone: Vec<u32> = self
            .stamps
            .keys()
            .copied()
            .filter(|id| !seen.contains(id))
            .collect();
        for id in gone {
            self.forget_id(id)?;
        }
        self.synced = true;
        self.paths.flush()
    }

    /// Queues the file at `path`, which changed or opened; one already waiting moves up to
    /// `priority` when that is sooner.
    pub fn touch(&mut self, path: &Path, priority: Priority) -> Result<()> {
        let id = self.paths.intern(path);
        self.queue(id.raw(), priority, true);
        self.paths.flush()
    }

    /// Forgets the file at `path`, which is gone.
    pub fn forget(&mut self, path: &Path) -> Result<()> {
        match self.paths.get(path) {
            Some(id) => self.forget_id(id.raw()),
            None => Ok(()),
        }
    }

    fn forget_id(&mut self, id: u32) -> Result<()> {
        self.waiting.remove(&id);
        self.partial.remove(&id);
        if self.stamps.remove(&id).is_some() {
            self.stamps_changed = true;
        }
        self.indexes.remove_file(FileId::new(id))
    }

    /// Queues file `id` for every index (`all`), or for the indexes being built alone.
    fn queue(&mut self, id: u32, priority: Priority, all: bool) {
        if self.waiting.is_empty() {
            self.done = 0;
        }
        if all {
            self.partial.remove(&id);
        } else if !self.waiting.contains_key(&id) {
            self.partial.insert(id);
        }
        match self.waiting.get(&id) {
            Some(waits) if *waits <= priority => return,
            _ => {}
        }
        self.waiting.insert(id, priority);
        self.queues[priority as usize].push_back(id);
    }

    /// The next file to index, soonest first.
    fn next(&mut self) -> Option<u32> {
        for at in 0..self.queues.len() {
            while let Some(id) = self.queues[at].pop_front() {
                // A file that moved up waits in a sooner queue too.
                if self.waiting.get(&id).is_some_and(|p| *p as usize == at) {
                    self.waiting.remove(&id);
                    return Some(id);
                }
            }
        }
        None
    }

    /// Indexes up to `max` waiting files, soonest first; how many it did.
    ///
    /// A pipeline: worker threads take the files one by one, read them and compute what the
    /// indexes find in them, while this thread takes each result into the indexes as it
    /// arrives, so that computing and writing go on at the same time.
    pub fn run(&mut self, max: usize) -> Result<usize> {
        let mut batch = Vec::new();
        while batch.len() < max {
            let Some(id) = self.next() else {
                break;
            };
            // A file only the indexes being built need goes through them alone, unless it
            // changed since its stamp.
            let only = if self.partial.remove(&id) {
                self.stamps.get(&id).copied()
            } else {
                None
            };
            if let Some(path) = self.paths.path(FileId::new(id)) {
                batch.push((id, path.to_path_buf(), only));
            }
            self.done += 1;
        }
        let count = batch.len();
        if count == 0 {
            self.built()?;
            return Ok(0);
        }
        // One core stays with this thread: taking results in is what the others wait for.
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get().saturating_sub(1))
            .clamp(1, MAX_THREADS)
            .min(count);
        let computer = self.indexes.computer();
        // A copy: this thread changes the project while the workers read it.
        let building = self.building.clone();
        let building = &building;
        let next = AtomicUsize::new(0);
        let (send, receive) = mpsc::sync_channel::<(u32, Option<Read>)>(threads * 4);
        std::thread::scope(|scope| {
            let workers: Vec<_> = (0..threads)
                .map(|_| {
                    let (send, batch, next, computer) = (send.clone(), &batch, &next, &computer);
                    scope.spawn(move || {
                        while let Some((id, path, only)) =
                            batch.get(next.fetch_add(1, Ordering::Relaxed))
                        {
                            let only = only.map(|stamp| (building, stamp));
                            let result = read(computer, *id, path, only);
                            // The receiver is gone when taking in failed: stop.
                            if send.send((*id, result)).is_err() {
                                break;
                            }
                        }
                    })
                })
                .collect();
            drop(send);
            let taken = receive
                .iter()
                .try_for_each(|(id, result)| self.take(id, result));
            drop(receive);
            // A worker that panicked leaves its files unstamped: the next sync queues them.
            for worker in workers {
                let _ = worker.join();
            }
            taken
        })?;
        if self.partial.is_empty() {
            self.built()?;
        }
        Ok(count)
    }

    /// Notes that the indexes being built are complete once no file waits for them alone.
    fn built(&mut self) -> Result<()> {
        if self.partial.is_empty() && !self.building.is_empty() {
            self.building.clear();
            self.building_changed = true;
        }
        Ok(())
    }

    fn write_building(&mut self) -> Result<()> {
        let file = self.dir.join(BUILDING);
        if self.building.is_empty() {
            match fs::remove_file(&file) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(io_error(&file, &error)),
            }
        } else {
            let mut ids: Vec<&str> = self.building.iter().map(String::as_str).collect();
            ids.sort_unstable();
            write_file(&file, format!("{}\n", ids.join("\n")).as_bytes())?;
        }
        self.building_changed = false;
        Ok(())
    }

    /// Takes what was read of file `id` into the indexes; a file that is gone is forgotten.
    fn take(&mut self, id: u32, result: Option<Read>) -> Result<()> {
        match result {
            None => self.forget_id(id),
            Some((stamp, computed)) => {
                self.indexes.apply(computed?)?;
                self.stamps.insert(id, stamp);
                self.stamps_changed = true;
                Ok(())
            }
        }
    }

    /// Writes the indexes, then the stamps.
    pub fn flush(&mut self) -> Result<()> {
        self.paths.flush()?;
        self.indexes.flush()?;
        if self.stamps_changed {
            write_stamps(&self.dir.join(STAMPS), &self.stamps)?;
            self.stamps_changed = false;
        }
        // Only once what was built is written.
        if self.building_changed {
            self.write_building()?;
        }
        Ok(())
    }
}

/// What the indexes found in a file, with the file's stamp.
type Read = (Stamp, Result<Computed>);

/// What the indexes find in the file `id` at `path`, with its stamp; none when it is gone.
/// With `only`, the indexes of the set go through it alone while it still has the stamp.
fn read(
    computer: &Computer,
    id: u32,
    path: &Path,
    only: Option<(&HashSet<String>, Stamp)>,
) -> Option<Read> {
    let metadata = fs::metadata(path).ok()?;
    let stamp = Stamp::of(&metadata);
    let only = only.and_then(|(ids, was)| (was == stamp).then_some(ids));
    let wanted = computer.accepts_any_of(path, only)
        && metadata.is_file()
        && metadata.len() <= MAX_FILE_BYTES;
    // Unreadable now (taken away meanwhile, no permission): indexed as empty.
    let content = if wanted {
        fs::read(path).unwrap_or_default()
    } else {
        Vec::new()
    };
    let input = IndexInput {
        file: FileId::new(id),
        path,
        content: &content,
    };
    let computed = computer.compute_for(&input, only);
    Some((stamp, computed))
}

fn read_stamps(file: &Path) -> Result<HashMap<u32, Stamp>> {
    let bytes = fs::read(file).map_err(|e| io_error(file, &e))?;
    if bytes.len() < STAMPS_MAGIC.len() + 8 {
        return Err(corrupt("stamps"));
    }
    let (body, sum) = bytes.split_at(bytes.len() - 4);
    if crc32fast::hash(body).to_le_bytes() != sum {
        return Err(corrupt("stamps"));
    }
    let mut reader = Reader::new(body);
    if reader.take(STAMPS_MAGIC.len())? != STAMPS_MAGIC || reader.u32_le()? != STAMPS_VERSION {
        return Err(corrupt("stamps"));
    }
    let count = reader.len()?;
    if count > reader.remaining() {
        return Err(corrupt("stamps"));
    }
    let mut stamps = HashMap::with_capacity(count);
    for _ in 0..count {
        let id = reader.u32_varint()?;
        let modified = reader.varint()?;
        let size = reader.varint()?;
        stamps.insert(id, Stamp { modified, size });
    }
    Ok(stamps)
}

fn write_stamps(file: &Path, stamps: &HashMap<u32, Stamp>) -> Result<()> {
    let mut out = STAMPS_MAGIC.to_vec();
    out.extend_from_slice(&STAMPS_VERSION.to_le_bytes());
    varint::put(&mut out, stamps.len() as u64);
    let mut ids: Vec<&u32> = stamps.keys().collect();
    ids.sort_unstable();
    for id in ids {
        let stamp = stamps[id];
        varint::put(&mut out, u64::from(*id));
        varint::put(&mut out, stamp.modified);
        varint::put(&mut out, stamp.size);
    }
    let sum = crc32fast::hash(&out);
    out.extend_from_slice(&sum.to_le_bytes());
    write_file(file, &out)
}

fn io_error(path: &Path, error: &std::io::Error) -> Error {
    Error::new("index.io")
        .with("path", path.display().to_string())
        .with("reason", error.to_string())
}

#[cfg(test)]
#[path = "project_test.rs"]
mod tests;
