use std::sync::Arc;
use std::thread;

use super::FileTable;
use crate::VfsPath;

fn p(text: &str) -> VfsPath {
    VfsPath::parse(text).expect(text)
}

#[test]
fn interns_paths_to_stable_ids() {
    let table = FileTable::new();
    let a = table.intern(&p("file:///a.txt"));
    let b = table.intern(&p("file:///b.txt"));
    assert_ne!(a, b);
    assert_eq!(
        table.intern(&p("file:///./a.txt")),
        a,
        "normalized paths share an id"
    );
    assert_eq!(table.lookup(&p("file:///b.txt")), Some(b));
    assert_eq!(table.lookup(&p("file:///c.txt")), None);
    assert_eq!(table.path(a), Some(p("file:///a.txt")));
    assert_eq!(table.len(), 2);
}

#[test]
fn concurrent_interning_agrees_on_ids() {
    let table = Arc::new(FileTable::new());
    let handles: Vec<_> = (0..8)
        .map(|_| {
            let table = Arc::clone(&table);
            thread::spawn(move || {
                (0..200)
                    .map(|i| table.intern(&p(&format!("file:///f{i}"))))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let results: Vec<_> = handles
        .into_iter()
        .map(|handle| handle.join().expect("thread"))
        .collect();
    assert!(results.windows(2).all(|pair| pair[0] == pair[1]));
    assert_eq!(table.len(), 200);
}
