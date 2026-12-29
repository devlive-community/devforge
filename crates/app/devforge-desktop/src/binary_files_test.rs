use super::*;

#[test]
fn only_files_with_zero_bytes_are_not_text() {
    let dir = tempfile::tempdir().expect("dir");
    let refused = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).expect("file");
        refuse(&path, false)
            .err()
            .map(|error| error.code().to_string())
    };
    assert_eq!(refused("a.txt", b"text\n"), None);
    assert_eq!(refused("empty", b""), None);
    assert_eq!(refused("latin", b"caf\xe9\n"), None);
    // UTF-16 says what it is.
    assert_eq!(refused("wide.txt", b"\xff\xfea\0b\0"), None);
    assert_eq!(
        refused("a.bin", b"\x7fELF\0\0").as_deref(),
        Some("document.binary")
    );
    assert_eq!(
        refuse(&dir.path().join("missing"), true).err().map(|_| ()),
        None
    );
    let document = dir.path().join("document");
    std::fs::write(&document, "looks like text").expect("write");
    assert!(refuse(&document, true).is_err());
}

#[test]
fn parts_are_read_up_to_the_end() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("a.bin");
    std::fs::write(&path, [1, 2, 3, 4]).expect("file");
    assert_eq!(part(&path, 1, 2).expect("part"), (4, vec![2, 3]));
    assert_eq!(part(&path, 3, 9).expect("part"), (4, vec![4]));
    assert_eq!(part(&path, 9, 9).expect("part"), (4, Vec::new()));
    let error = part(dir.path(), 0, 1).expect_err("a folder");
    assert_eq!(error.code(), "file.not-a-file");
}

#[test]
fn a_file_tells_when_it_was_written() {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("a.bin");
    let time = std::time::UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_000);
    let file = File::create(&path).expect("file");
    file.set_modified(time).expect("time");
    assert_eq!(modified(&path), 1_700_000_000_000);
    assert_eq!(modified(&dir.path().join("missing")), 0);
}

fn zip_of(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, content) in files {
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file(*name, options).expect("start");
        writer.write_all(content).expect("write");
    }
    writer.finish().expect("finish").into_inner()
}

#[test]
fn files_in_archives_are_listed_and_read() {
    let dir = tempfile::tempdir().expect("dir");
    let inner = zip_of(&[("deep/a.txt", b"deep")]);
    let disk = dir.path().join("a.zip");
    let write = |note: &[u8]| {
        let bytes = zip_of(&[
            ("b.bin", &[1, 0, 2, 3]),
            ("in.jar", &inner),
            ("note.txt", note),
        ]);
        std::fs::write(&disk, bytes).expect("write");
    };
    write(b"one");
    let files = BinaryFiles::new(Arc::new(ArchiveFileSystem::jar()));
    let listed = files.entries(&disk.display().to_string()).expect("list");
    let root = listed["root"].as_str().expect("root").to_string();
    assert!(root.starts_with("jar:///") && root.ends_with("/a.zip!/"));
    let names: Vec<&str> = listed["entries"]
        .as_array()
        .expect("entries")
        .iter()
        .filter_map(|e| e[0].as_str())
        .collect();
    assert_eq!(names, ["b.bin", "in.jar", "note.txt"]);
    assert_eq!(listed["entries"][0][1], 4);

    let part = |name: &str, from, length| {
        let (size, _, bytes) = files.part(&format!("{root}{name}"), from, length)?;
        Ok::<_, Error>((size, bytes))
    };
    assert_eq!(part("b.bin", 2, 9).expect("part"), (4, vec![2, 3]));
    assert_eq!(part("b.bin", 9, 9).expect("part"), (4, Vec::new()));
    let nested = files.entries(&format!("{root}in.jar")).expect("nested");
    assert_eq!(nested["root"], format!("{root}in.jar!/"));
    assert_eq!(part("in.jar!/deep/a.txt", 0, 9).expect("deep").1, b"deep");

    let refused = |name: &str, known| {
        let path = requested_path(&format!("{root}{name}")).expect("path");
        files
            .refuse(&path, known)
            .err()
            .map(|e| e.code().to_string())
    };
    assert_eq!(refused("note.txt", false), None);
    assert_eq!(
        refused("note.txt", true).as_deref(),
        Some("document.binary")
    );
    assert_eq!(refused("b.bin", false).as_deref(), Some("document.binary"));
    assert_eq!(refused("gone", false).as_deref(), Some("vfs.io.not-found"));

    // The archive was written anew.
    assert_eq!(part("note.txt", 0, 9).expect("note").1, b"one");
    write(b"longer");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let file = File::options().write(true).open(&disk).expect("open");
    file.set_modified(later).expect("time");
    assert_eq!(part("note.txt", 0, 9).expect("note").1, b"longer");
}
