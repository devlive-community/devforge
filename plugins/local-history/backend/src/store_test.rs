use super::*;

#[test]
fn snapshots_are_kept_once_per_content_and_listed_newest_first() {
    let temp = tempfile::tempdir().expect("temp");
    let store = Store::open(temp.path()).expect("open");
    let file = Path::new("/p/A.java");
    let first = store.record(file, b"one", Label::Open, 10).expect("record");
    assert!(first.is_some());
    // The same content again is not a new snapshot.
    assert_eq!(
        store.record(file, b"one", Label::Save, 20).expect("record"),
        None
    );
    let second = store.record(file, b"two", Label::Save, 30).expect("record");
    // Back to an earlier content is one.
    store
        .record(file, b"one", Label::Save, 40)
        .expect("record")
        .expect("taken");
    let entries = store.list(file).expect("list");
    assert_eq!(
        entries.iter().map(|e| e.time).collect::<Vec<_>>(),
        [40, 30, 10]
    );
    assert_eq!(entries[2].label, Label::Open);
    assert_eq!(entries[1].size, 3);
    let (path, bytes) = store.content(second.expect("taken")).expect("content");
    assert_eq!((path.as_path(), bytes.as_slice()), (file, &b"two"[..]));
    // Contents are stored once: two blobs for three snapshots.
    let blobs: usize = std::fs::read_dir(temp.path().join("blobs"))
        .expect("blobs")
        .map(|dir| {
            std::fs::read_dir(dir.expect("dir").path())
                .expect("dir")
                .count()
        })
        .sum();
    assert_eq!(blobs, 2);
    assert_eq!(
        store.content(999).expect_err("unknown").code(),
        "history.unknown"
    );
    assert!(store.list(Path::new("/p/B.java")).expect("list").is_empty());
}

#[test]
fn pruning_forgets_old_snapshots_and_their_contents() {
    let temp = tempfile::tempdir().expect("temp");
    let store = Store::open(temp.path()).expect("open");
    let a = Path::new("/p/a.txt");
    let b = Path::new("/p/b.txt");
    store.record(a, b"old", Label::Save, 1).expect("record");
    store.record(a, b"mid", Label::Save, 50).expect("record");
    store.record(a, b"new", Label::Save, 100).expect("record");
    store.record(b, b"mid", Label::Save, 60).expect("record");
    // Before 10 goes; then a keeps its newest one.
    assert_eq!(store.prune(10, 1).expect("prune"), 2);
    assert_eq!(store.list(a).expect("list").len(), 1);
    assert_eq!(store.list(b).expect("list").len(), 1);
    // "mid" is still b's; "old" is gone.
    let left: Vec<String> = std::fs::read_dir(temp.path().join("blobs"))
        .expect("blobs")
        .flat_map(|dir| std::fs::read_dir(dir.expect("dir").path()).expect("dir"))
        .map(|f| f.expect("file").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left.len(), 2);
    assert_eq!(store.prune(10, 1).expect("prune"), 0);
    // Reopened, the store has what it had.
    drop(store);
    let again = Store::open(temp.path()).expect("open");
    assert_eq!(again.list(a).expect("list")[0].time, 100);
}
