use std::collections::HashMap;
use std::ops::ControlFlow;

use super::{SharedBuilder, SharedIndex, valid_shared_key};
use crate::file_index::Entries;

fn entries(pairs: &[(&str, &[u8])]) -> Entries {
    pairs
        .iter()
        .map(|(key, value)| (key.as_bytes().to_vec(), value.to_vec()))
        .collect()
}

fn builder() -> SharedBuilder {
    let mut builder = SharedBuilder::new(
        "jdk-21-abc",
        &[
            ("java.classes".to_string(), 7),
            ("java.members".to_string(), 3),
        ],
    );
    let mut first = HashMap::new();
    first.insert("java.classes".to_string(), entries(&[("String", b"")]));
    first.insert(
        "java.members".to_string(),
        entries(&[("length", b""), ("chars", b"")]),
    );
    first.insert("other.index".to_string(), entries(&[("dropped", b"")]));
    builder.add("jrt:/java.base/java/lang/String.class", &first);
    let mut second = HashMap::new();
    second.insert(
        "java.classes".to_string(),
        entries(&[("StringBuilder", b"\x01")]),
    );
    second.insert("java.members".to_string(), entries(&[("length", b"\x02")]));
    builder.add("jrt:/java.base/java/lang/StringBuilder.class", &second);
    builder
}

#[test]
fn a_bundle_reads_back_what_was_built() {
    let built = builder();
    assert_eq!(built.files(), 2);
    let read = SharedIndex::decode(&built.encode("0.4.0")).expect("reads");
    assert_eq!(read.key(), "jdk-21-abc");
    assert_eq!(read.platform(), "0.4.0");
    assert_eq!(read.file_count(), 2);
    assert_eq!(
        read.path(1),
        Some("jrt:/java.base/java/lang/StringBuilder.class")
    );
    assert_eq!(read.path(2), None);
    assert_eq!(
        read.index_versions().into_iter().collect::<Vec<_>>(),
        [("java.classes", 7), ("java.members", 3)],
        "an index the bundle was not built with is dropped"
    );
    assert_eq!(
        read.get("java.members", 3, b"length"),
        [(0, Vec::new()), (1, vec![2])]
    );
    assert!(read.get("java.members", 3, b"missing").is_empty());
    assert!(
        read.get("java.members", 4, b"length").is_empty(),
        "another version offers nothing"
    );

    let mut keys = Vec::new();
    read.scan_prefix("java.classes", 7, b"Str", |key, files| {
        keys.push((String::from_utf8_lossy(key).into_owned(), files.len()));
        ControlFlow::Continue(())
    });
    assert_eq!(
        keys,
        [("String".to_string(), 1), ("StringBuilder".to_string(), 1)]
    );
    let mut first = Vec::new();
    read.scan_prefix("java.classes", 7, b"", |key, _| {
        first.push(key.to_vec());
        ControlFlow::Break(())
    });
    assert_eq!(first, [b"String".to_vec()]);
}

#[test]
fn a_cut_changed_or_foreign_bundle_is_refused() {
    let bytes = builder().encode("0.4.0");
    let codes = |bytes: &[u8]| {
        SharedIndex::decode(bytes)
            .expect_err("refused")
            .code()
            .to_string()
    };
    assert_eq!(codes(&bytes[..bytes.len() - 1]), "index.shared.corrupt");
    let mut changed = bytes.clone();
    changed[20] ^= 1;
    assert_eq!(codes(&changed), "index.shared.corrupt");
    assert_eq!(
        codes(b"not a bundle at all, not at all......."),
        "index.shared.corrupt"
    );
    assert_eq!(codes(b""), "index.shared.corrupt");
}

#[test]
fn bundles_are_written_whole_to_disk() {
    let dir = tempfile::tempdir().expect("temp");
    let path = dir.path().join("shared").join("jdk-21-abc.dfsi");
    builder().write(&path, "0.4.0").expect("writes");
    assert!(!path.with_extension("partial").exists());
    let read = SharedIndex::open(&path).expect("opens");
    assert_eq!(read.key(), "jdk-21-abc");
    let missing = SharedIndex::open(&dir.path().join("none.dfsi")).expect_err("missing");
    assert_eq!(missing.code(), "index.io");
}

#[test]
fn keys_name_files_safely() {
    for key in ["jdk-21.0.2-temurin-0a1b", "a", "A_b.c-d"] {
        assert!(valid_shared_key(key), "{key}");
    }
    for key in ["", ".hidden", "a/b", "..", "a b", "ä", &"x".repeat(129)] {
        assert!(!valid_shared_key(key), "{key}");
    }
}
