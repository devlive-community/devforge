use std::path::Path;

use super::{PATHS, PathIds};

#[test]
fn ids_come_back_with_their_paths() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join(PATHS);
    let mut ids = PathIds::open(&file).expect("opens");
    let a = ids.intern(Path::new("/p/a.txt"));
    let b = ids.intern(Path::new("/p/b.txt"));
    assert_eq!(ids.intern(Path::new("/p/a.txt")), a);
    ids.flush().expect("flushes");
    let c = ids.intern(Path::new("/p/c.txt"));
    // Not written: gone after a restart, and so never seen by a segment.
    drop(ids);

    let mut again = PathIds::open(&file).expect("opens");
    assert_eq!(again.get(Path::new("/p/a.txt")), Some(a));
    assert_eq!(again.get(Path::new("/p/b.txt")), Some(b));
    assert_eq!(again.get(Path::new("/p/c.txt")), None);
    assert_eq!(again.intern(Path::new("/p/c.txt")), c);
    assert_eq!(again.path(b), Some(Path::new("/p/b.txt")));
}

#[test]
fn a_record_cut_short_is_dropped_and_a_foreign_file_refused() {
    let dir = tempfile::tempdir().expect("temp");
    let file = dir.path().join(PATHS);
    let mut ids = PathIds::open(&file).expect("opens");
    ids.intern(Path::new("/p/a.txt"));
    ids.intern(Path::new("/p/b.txt"));
    ids.flush().expect("flushes");
    let bytes = std::fs::read(&file).expect("read");
    std::fs::write(&file, &bytes[..bytes.len() - 2]).expect("cut");
    let mut cut = PathIds::open(&file).expect("opens");
    assert_eq!(cut.len(), 1);
    cut.intern(Path::new("/p/z.txt"));
    cut.flush().expect("flushes");
    assert_eq!(PathIds::open(&file).expect("opens").len(), 2);

    std::fs::write(&file, b"not ids at all").expect("write");
    let error = PathIds::open(&file).expect_err("foreign");
    assert_eq!(error.code(), "index.paths-unreadable");
}
