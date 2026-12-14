use serde_json::json;

use super::{Log, read_dir};
use crate::record::{Record, category};

fn record(at: u64, used: serde_json::Value, other: serde_json::Value) -> Record {
    Record {
        at,
        capability: "definition".into(),
        language: "java".into(),
        used: "org.example.native/java".into(),
        other: "org.example.jdt/jdtls".into(),
        file: "0011223344556677".into(),
        category: category(&used, &other),
        used_answer: used,
        other_answer: other,
    }
}

#[test]
fn records_are_read_back_oldest_first_across_rotations() {
    let dir = tempfile::tempdir().expect("dir");
    let shadow = dir.path().join("shadow");
    // Small files: each record past the first of a file rotates it.
    let log = Log::with_limits(&shadow, 1, 2);
    for at in 1..=4 {
        log.write(&record(at, json!([at]), json!([at])))
            .expect("write");
    }
    let (records, unreadable) = read_dir(&shadow).expect("read");
    assert_eq!(unreadable, 0);
    // Two rotated files kept and the current one: the oldest record is gone.
    let times: Vec<u64> = records.iter().map(|r| r.at).collect();
    assert_eq!(times, [2, 3, 4]);
    assert!(records.iter().all(super::Record::same));
}

#[test]
fn lines_that_are_no_record_are_counted_not_read() {
    let dir = tempfile::tempdir().expect("dir");
    let log = Log::new(dir.path());
    log.write(&record(7, json!(["a"]), json!(["b"])))
        .expect("write");
    let current = dir.path().join("shadow.jsonl");
    let mut text = std::fs::read_to_string(&current).expect("read");
    text.push_str("not json\n\n");
    std::fs::write(&current, text).expect("write");
    let (records, unreadable) = read_dir(dir.path()).expect("read");
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].category, "disjoint");
    assert_eq!(unreadable, 1);
    assert_eq!(
        read_dir(&dir.path().join("none")).expect("none"),
        (Vec::new(), 0)
    );
}
