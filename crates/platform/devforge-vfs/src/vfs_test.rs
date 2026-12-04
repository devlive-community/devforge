use std::fs;
use std::sync::Arc;

use devforge_base::Result;

use super::Vfs;
use crate::{DirEntry, FileKind, FileSystemProvider, Metadata, VfsPath};

#[derive(Debug)]
struct MemoryProvider;

impl FileSystemProvider for MemoryProvider {
    fn scheme(&self) -> &str {
        "untitled"
    }

    fn metadata(&self, _path: &VfsPath) -> Result<Metadata> {
        Ok(Metadata {
            kind: FileKind::File,
            len: 5,
            modified_ms: None,
            readonly: false,
            symlink: false,
        })
    }

    fn read(&self, _path: &VfsPath) -> Result<Vec<u8>> {
        Ok(b"hello".to_vec())
    }

    fn read_dir(&self, _path: &VfsPath) -> Result<Vec<DirEntry>> {
        Ok(Vec::new())
    }
}

#[test]
fn routes_by_scheme_and_interns_ids() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("a.txt"), "disk").expect("write");
    let vfs = Vfs::new();
    vfs.register(Arc::new(MemoryProvider));

    let disk = VfsPath::from_local(&dir.path().join("a.txt")).expect("absolute");
    let memory = VfsPath::parse("untitled:///Untitled-1").expect("valid");
    assert_eq!(vfs.read(&disk).expect("disk"), b"disk");
    assert_eq!(vfs.read(&memory).expect("memory"), b"hello");

    let id = vfs.file_id(&memory);
    assert_eq!(vfs.path(id).expect("known"), memory);
    assert_eq!(vfs.file_id(&memory), id);
}

#[test]
fn reports_unknown_schemes_and_read_only_providers() {
    let vfs = Vfs::new();
    let jar = VfsPath::parse("jar:///a.jar!/A.class").expect("valid");
    assert_eq!(
        vfs.read(&jar).expect_err("unknown").code(),
        "vfs.scheme.unsupported"
    );

    vfs.register(Arc::new(MemoryProvider));
    let memory = VfsPath::parse("untitled:///x").expect("valid");
    assert_eq!(
        vfs.delete(&memory).expect_err("read only").code(),
        "vfs.read-only"
    );
    assert!(vfs.unregister("untitled"));
    assert_eq!(
        vfs.read(&memory).expect_err("gone").code(),
        "vfs.scheme.unsupported"
    );
}

#[test]
fn refuses_cross_scheme_rename() {
    let vfs = Vfs::new();
    let from = VfsPath::parse("file:///a").expect("valid");
    let to = VfsPath::parse("untitled:///a").expect("valid");
    assert_eq!(
        vfs.rename(&from, &to).expect_err("cross").code(),
        "vfs.rename.cross-scheme"
    );
}
