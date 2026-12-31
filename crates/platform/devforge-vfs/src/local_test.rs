use std::fs;

use super::LocalFileSystem;
use crate::{FileKind, FileSystemProvider, VfsPath};

fn path_of(dir: &tempfile::TempDir, relative: &str) -> VfsPath {
    VfsPath::from_local(&dir.path().join(relative)).expect("absolute")
}

#[test]
fn reads_files_metadata_and_directories() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir(dir.path().join("src")).expect("mkdir");
    fs::write(dir.path().join("src/Main.java"), "class Main {}").expect("write");
    fs::write(dir.path().join("pom.xml"), "<project/>").expect("write");
    let fs_provider = LocalFileSystem::new();

    let main = path_of(&dir, "src/Main.java");
    assert_eq!(fs_provider.read(&main).expect("read"), b"class Main {}");
    let meta = fs_provider.metadata(&main).expect("metadata");
    assert_eq!(meta.kind, FileKind::File);
    assert_eq!(meta.len, 13);
    assert!(meta.modified_ms.is_some());
    assert!(!meta.symlink);

    let root = VfsPath::from_local(dir.path()).expect("absolute");
    let names: Vec<_> = fs_provider
        .read_dir(&root)
        .expect("read_dir")
        .into_iter()
        .map(|entry| (entry.path.file_name().map(str::to_owned), entry.kind))
        .collect();
    assert_eq!(
        names,
        vec![
            (Some("pom.xml".to_string()), FileKind::File),
            (Some("src".to_string()), FileKind::Directory),
        ]
    );
}

#[test]
fn creates_renames_and_deletes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fs_provider = LocalFileSystem::new();
    let nested = path_of(&dir, "a/b/c");
    fs_provider.create_dir_all(&nested).expect("mkdir");
    fs::write(dir.path().join("a/b/c/f.txt"), "x").expect("write");

    let renamed = path_of(&dir, "a/renamed");
    fs_provider
        .rename(&path_of(&dir, "a/b"), &renamed)
        .expect("rename");
    assert!(dir.path().join("a/renamed/c/f.txt").exists());

    fs_provider.delete(&renamed).expect("delete dir");
    assert!(!dir.path().join("a/renamed").exists());
}

#[test]
fn maps_missing_files_to_error_codes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fs_provider = LocalFileSystem::new();
    let missing = path_of(&dir, "missing.txt");
    assert_eq!(
        fs_provider.read(&missing).expect_err("missing").code(),
        "vfs.io.not-found"
    );
    assert_eq!(
        fs_provider.metadata(&missing).expect_err("missing").code(),
        "vfs.io.not-found"
    );
}

#[cfg(unix)]
#[test]
fn reports_symlink_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join("target.txt"), "data").expect("write");
    std::os::unix::fs::symlink(dir.path().join("target.txt"), dir.path().join("link.txt"))
        .expect("symlink");
    let meta = LocalFileSystem::new()
        .metadata(&path_of(&dir, "link.txt"))
        .expect("metadata");
    assert!(meta.symlink);
    assert_eq!(meta.kind, FileKind::File);
    assert_eq!(meta.len, 4);
}

#[test]
fn rejects_foreign_schemes() {
    let path = VfsPath::parse("jar:///a.jar!/A.class").expect("valid");
    let error = LocalFileSystem::new().read(&path).expect_err("scheme");
    assert_eq!(error.code(), "vfs.scheme.mismatch");
}

#[test]
fn writes_atomically_and_leaves_no_temp_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let fs_provider = LocalFileSystem::new();
    let file = path_of(&dir, "Main.java");
    fs_provider.write(&file, b"v1").expect("create");
    fs_provider.write(&file, b"version two").expect("overwrite");
    assert_eq!(
        fs::read(dir.path().join("Main.java")).expect("read"),
        b"version two"
    );
    let leftovers: Vec<_> = fs::read_dir(dir.path())
        .expect("list")
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".devforge-save-")
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn write_fails_cleanly_when_the_directory_is_missing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let error = LocalFileSystem::new()
        .write(&path_of(&dir, "missing/dir/a.txt"), b"x")
        .expect_err("missing dir");
    assert_eq!(error.code(), "vfs.io.not-found");
}

#[cfg(unix)]
#[test]
fn write_preserves_permissions_and_symlinks() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("run.sh");
    fs::write(&script, "#!/bin/sh\n").expect("write");
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).expect("chmod");
    std::os::unix::fs::symlink(&script, dir.path().join("link.sh")).expect("symlink");

    let fs_provider = LocalFileSystem::new();
    fs_provider
        .write(&path_of(&dir, "link.sh"), b"#!/bin/sh\necho hi\n")
        .expect("write through link");

    let link_meta = fs::symlink_metadata(dir.path().join("link.sh")).expect("meta");
    assert!(
        link_meta.file_type().is_symlink(),
        "the link itself is kept"
    );
    assert_eq!(fs::read(&script).expect("read"), b"#!/bin/sh\necho hi\n");
    let mode = fs::metadata(&script).expect("meta").permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
}

#[test]
fn a_file_being_saved_is_not_listed() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::write(dir.path().join(".devforge-save-x1"), "half").expect("write");
    fs::write(dir.path().join("a.txt"), "whole").expect("write");
    let root = VfsPath::from_local(dir.path()).expect("absolute");
    let listed = LocalFileSystem::new().read_dir(&root).expect("list");
    assert_eq!(listed.len(), 1);
    assert!(listed[0].path.path().ends_with("/a.txt"));
}
