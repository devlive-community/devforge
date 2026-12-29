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
