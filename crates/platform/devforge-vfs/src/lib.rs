//! Virtual file system.
//!
//! Every file the IDE knows about, whether on disk, inside an archive, in a JDK image or
//! produced by a plugin, is addressed by a [`VfsPath`] and identified by a stable [`FileId`].
//! Plugins never touch the real file system directly; they go through the VFS.

mod archive;
mod encoding;
mod file_table;
mod local;
mod path;
mod provider;
mod vfs;
mod watch;

pub use archive::{ArchiveEntry, ArchiveFileSystem, ZipTime};
pub use devforge_base::FileId;
pub use encoding::{
    DecodedText, GUESS, LineSeparator, TextFormat, decode_text, decode_text_as, encode_text,
    told_by_bytes,
};
pub use file_table::FileTable;
pub use local::{LocalFileSystem, half_saved};
pub use path::{Scheme, VfsPath};
pub use provider::{DirEntry, FileKind, FileSystemProvider, Metadata};
pub use vfs::Vfs;
pub use watch::{ChangeCoalescer, ChangeKind, FileWatcher, VfsChangeSet, WatchConfig};
