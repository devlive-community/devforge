use std::path::Path;

use devforge_base::FileId;
use roaring::RoaringBitmap;

use super::{TrigramIndexer, TrigramQuery, trigrams};
use crate::file_index::Options;
use crate::indexes::{FileIndexes, IndexInput};

fn t(text: &str) -> TrigramQuery {
    let bytes = text.as_bytes();
    TrigramQuery::Trigram([bytes[0], bytes[1], bytes[2]])
}

fn and(texts: &[&str]) -> TrigramQuery {
    TrigramQuery::And(texts.iter().map(|x| t(x)).collect())
}

#[test]
fn trigrams_fold_ascii_case_and_skip_binary_files() {
    let found: Vec<String> = trigrams(b"AbcD")
        .into_iter()
        .map(|t| String::from_utf8_lossy(&t).into_owned())
        .collect();
    assert_eq!(found, ["abc", "bcd"]);
    assert!(trigrams(b"ab").is_empty());
    assert!(trigrams(b"text\0more text").is_empty());
}

#[test]
fn a_literal_needs_every_trigram() {
    assert_eq!(TrigramQuery::literal("Hello"), and(&["ell", "hel", "llo"]));
    assert_eq!(TrigramQuery::literal("hi"), TrigramQuery::All);
}

#[test]
fn a_regex_needs_what_every_match_holds() {
    let regex = |p: &str| TrigramQuery::regex(p, true).expect("valid");
    assert_eq!(regex("foo.*bar"), and(&["foo", "bar"]));
    assert_eq!(
        regex("(alpha|beta)x"),
        TrigramQuery::Or(vec![and(&["alp", "lph", "pha"]), and(&["bet", "eta"])])
    );
    assert_eq!(
        regex("a|bc"),
        TrigramQuery::All,
        "a short branch asks nothing"
    );
    assert_eq!(regex("(abc)?def"), t("def"));
    assert_eq!(regex("(abc)+"), t("abc"));
    assert_eq!(regex("[a-z]+"), TrigramQuery::All);
    assert_eq!(regex(r"\bword\b"), and(&["ord", "wor"]));
    // Case ignored: each letter is a class of both cases, which the index folds anyway.
    assert_eq!(
        TrigramQuery::regex("Word", false).expect("valid"),
        and(&["ord", "wor"])
    );
    let error = TrigramQuery::regex("(", true).expect_err("invalid");
    assert_eq!(error.code(), "index.regex-invalid");
}

#[test]
fn a_query_narrows_the_files_and_keeps_every_match() {
    let dir = tempfile::tempdir().expect("temp");
    let mut indexes = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    indexes
        .add(std::sync::Arc::new(TrigramIndexer))
        .expect("adds");
    let files = [
        "fn alpha() {}",
        "let BETA = 2;",
        "alphabet soup",
        "binary\0alpha",
    ];
    for (at, text) in files.iter().enumerate() {
        indexes
            .index_file(&IndexInput {
                file: FileId::new(at as u32),
                path: Path::new("f.txt"),
                content: text.as_bytes(),
            })
            .expect("indexes");
    }
    let ids = |query: TrigramQuery| -> Option<Vec<u32>> {
        query
            .candidates(&indexes)
            .expect("reads")
            .map(|files: RoaringBitmap| files.iter().collect())
    };
    assert_eq!(ids(TrigramQuery::literal("alpha")), Some(vec![0, 2]));
    assert_eq!(ids(TrigramQuery::literal("beta")), Some(vec![1]));
    assert_eq!(ids(TrigramQuery::literal("gamma")), Some(vec![]));
    assert_eq!(
        ids(TrigramQuery::regex("alpha|beta", false).expect("valid")),
        Some(vec![0, 1, 2])
    );
    assert_eq!(ids(TrigramQuery::regex(".*", true).expect("valid")), None);
}
