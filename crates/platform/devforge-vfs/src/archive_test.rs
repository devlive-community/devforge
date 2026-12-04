use std::io::{Cursor, Write};
use std::path::Path;

use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipWriter};

use super::ArchiveFileSystem;
use crate::{FileKind, FileSystemProvider, VfsPath};

fn zip_bytes(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    for (name, content) in files {
        if name.ends_with('/') {
            writer.add_directory(*name, options).expect("dir");
        } else {
            writer.start_file(*name, options).expect("start");
            writer.write_all(content).expect("write");
        }
    }
    writer.finish().expect("finish").into_inner()
}

fn jar_path(archive: &Path, entry: &str) -> VfsPath {
    let local = VfsPath::from_local(archive).expect("absolute");
    VfsPath::parse(&format!("jar://{}!/{entry}", local.path())).expect("valid")
}

#[test]
fn lists_and_reads_entries_with_synthesized_directories() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jar = dir.path().join("lib.jar");
    std::fs::write(
        &jar,
        zip_bytes(&[
            ("META-INF/MANIFEST.MF", b"Manifest-Version: 1.0\n"),
            ("org/demo/App.class", b"\xCA\xFE\xBA\xBE"),
            ("org/demo/util/Strings.class", b"\xCA\xFE"),
        ]),
    )
    .expect("write jar");
    let provider = ArchiveFileSystem::jar();

    let class = jar_path(&jar, "org/demo/App.class");
    assert_eq!(provider.read(&class).expect("read"), b"\xCA\xFE\xBA\xBE");
    assert_eq!(provider.metadata(&class).expect("meta").len, 4);
    assert!(provider.metadata(&class).expect("meta").readonly);

    let names = |entry: &str| -> Vec<(String, FileKind)> {
        provider
            .read_dir(&jar_path(&jar, entry))
            .expect("read_dir")
            .into_iter()
            .map(|e| (e.path.file_name().unwrap_or_default().to_string(), e.kind))
            .collect()
    };
    assert_eq!(
        names(""),
        vec![
            ("META-INF".to_string(), FileKind::Directory),
            ("org".to_string(), FileKind::Directory),
        ]
    );
    assert_eq!(
        names("org/demo"),
        vec![
            ("App.class".to_string(), FileKind::File),
            ("util".to_string(), FileKind::Directory),
        ]
    );
}

#[test]
fn reads_nested_archives() {
    let dir = tempfile::tempdir().expect("tempdir");
    let inner = zip_bytes(&[("C.class", b"inner")]);
    let outer = dir.path().join("app.zip");
    std::fs::write(&outer, zip_bytes(&[("lib/", b""), ("lib/b.jar", &inner)])).expect("write");

    let local = VfsPath::from_local(&outer).expect("absolute");
    let nested =
        VfsPath::parse(&format!("jar://{}!/lib/b.jar!/C.class", local.path())).expect("valid");
    assert_eq!(
        ArchiveFileSystem::jar().read(&nested).expect("read"),
        b"inner"
    );
}

#[test]
fn reopens_archives_changed_on_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jar = dir.path().join("lib.jar");
    let provider = ArchiveFileSystem::jar();
    std::fs::write(&jar, zip_bytes(&[("a.txt", b"one")])).expect("write");
    assert_eq!(
        provider.read(&jar_path(&jar, "a.txt")).expect("read"),
        b"one"
    );

    std::fs::write(&jar, zip_bytes(&[("a.txt", b"second version")])).expect("rewrite");
    assert_eq!(
        provider.read(&jar_path(&jar, "a.txt")).expect("read"),
        b"second version"
    );
}

#[test]
fn reports_errors_with_codes() {
    let dir = tempfile::tempdir().expect("tempdir");
    let jar = dir.path().join("lib.jar");
    std::fs::write(&jar, zip_bytes(&[("dir/a.txt", b"x")])).expect("write");
    let provider = ArchiveFileSystem::jar();

    let code =
        |result: devforge_base::Result<Vec<u8>>| result.expect_err("error").code().to_string();
    assert_eq!(
        code(provider.read(&jar_path(&jar, "missing"))),
        "vfs.io.not-found"
    );
    assert_eq!(
        code(provider.read(&jar_path(&jar, "dir"))),
        "vfs.io.is-a-directory"
    );

    std::fs::write(dir.path().join("broken.jar"), b"not a zip").expect("write");
    let broken = jar_path(&dir.path().join("broken.jar"), "a");
    assert_eq!(code(provider.read(&broken)), "vfs.archive.corrupt");

    let plain = VfsPath::parse("jar:///no/entry.jar").expect("valid");
    assert_eq!(code(provider.read(&plain)), "vfs.archive.not-an-entry");
}
