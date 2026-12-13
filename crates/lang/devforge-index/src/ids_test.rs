use std::path::Path;
use std::sync::Arc;

use devforge_base::FileId;

use super::{IdIndexer, IdLanguage, IdSyntax, files_with_id, place};
use crate::file_index::{Entries, Options};
use crate::indexes::{FileIndexer, FileIndexes, IndexInput};

fn java() -> IdLanguage {
    IdLanguage {
        extensions: vec![".java".into()],
        filenames: Vec::new(),
        syntax: IdSyntax {
            line_comments: vec!["//".into()],
            block_comments: vec![("/*".into(), "*/".into())],
            strings: vec!["\"\"\"".into(), "\"".into(), "'".into()],
            escape: Some(b'\\'),
            word_chars: b"_$".to_vec(),
        },
    }
}

fn index(indexer: &IdIndexer, path: &str, text: &str) -> Entries {
    indexer.index(&IndexInput {
        file: FileId::new(0),
        path: Path::new(path),
        content: text.as_bytes(),
    })
}

/// Each word with the places it stands in.
fn places(entries: &Entries) -> Vec<(String, u8)> {
    entries
        .iter()
        .map(|(word, value)| (String::from_utf8_lossy(word).into_owned(), value[0]))
        .collect()
}

#[test]
fn words_are_told_apart_by_where_they_stand() {
    let indexer = IdIndexer::new(vec![java()]);
    let text =
        "class $User_1 { // owner\n  String s = \"name \\\" user\"; /* Note\n */ int x9 = 0x1F; }";
    let found = places(&index(&indexer, "A.java", text));
    let get = |word: &str| found.iter().find(|(w, _)| w == word).map(|(_, p)| *p);
    assert_eq!(get("class"), Some(place::CODE));
    assert_eq!(get("$User_1"), Some(place::CODE));
    assert_eq!(get("owner"), Some(place::COMMENT));
    assert_eq!(get("name"), Some(place::STRING));
    assert_eq!(
        get("user"),
        Some(place::STRING),
        "an escaped quote does not end the string"
    );
    assert_eq!(get("Note"), Some(place::COMMENT));
    assert_eq!(get("x9"), Some(place::CODE));
    assert_eq!(get("String"), Some(place::CODE));
    assert_eq!(get("x1F"), None, "a number is no word");
    assert_eq!(get("1F"), None);
}

#[test]
fn a_word_in_several_places_has_them_all() {
    let indexer = IdIndexer::new(vec![java()]);
    let found = places(&index(
        &indexer,
        "A.java",
        "Foo f; // Foo\nString s = \"Foo\";",
    ));
    let foo = found.iter().find(|(w, _)| w == "Foo").map(|(_, p)| *p);
    assert_eq!(foo, Some(place::CODE | place::COMMENT | place::STRING));
}

#[test]
fn strings_of_one_character_end_with_the_line_and_text_blocks_do_not() {
    let indexer = IdIndexer::new(vec![java()]);
    let text = "a = \"open\nback; b = \"\"\"\nblock \"x\" lines\n\"\"\"; after";
    let found = places(&index(&indexer, "A.java", text));
    let get = |word: &str| found.iter().find(|(w, _)| w == word).map(|(_, p)| *p);
    assert_eq!(get("open"), Some(place::STRING));
    assert_eq!(get("back"), Some(place::CODE));
    assert_eq!(get("block"), Some(place::STRING));
    assert_eq!(get("lines"), Some(place::STRING));
    assert_eq!(get("after"), Some(place::CODE));
}

#[test]
fn unclosed_comments_and_strings_run_to_the_end() {
    let indexer = IdIndexer::new(vec![java()]);
    let found = places(&index(&indexer, "A.java", "x /* never closed"));
    assert_eq!(
        found,
        [
            ("closed".to_string(), place::COMMENT),
            ("never".to_string(), place::COMMENT),
            ("x".to_string(), place::CODE),
        ]
    );
}

#[test]
fn files_of_no_known_language_hold_text_and_binary_files_nothing() {
    let indexer = IdIndexer::new(vec![java()]);
    let found = places(&index(&indexer, "notes.md", "see Foo_bar // café 3d"));
    assert_eq!(
        found,
        [
            ("Foo_bar".to_string(), place::TEXT),
            ("café".to_string(), place::TEXT),
            ("see".to_string(), place::TEXT),
        ]
    );
    assert!(index(&indexer, "A.java", "class\0A").is_empty());
}

#[test]
fn file_names_match_ignoring_case() {
    let mut make = java();
    make.extensions.clear();
    make.filenames = vec!["Makefile".into()];
    make.syntax.line_comments = vec!["#".into()];
    let indexer = IdIndexer::new(vec![java(), make]);
    let found = places(&index(&indexer, "dir/MAKEFILE", "all: # build"));
    assert_eq!(
        found,
        [
            ("all".to_string(), place::CODE),
            ("build".to_string(), place::COMMENT)
        ]
    );
    let upper = places(&index(&indexer, "B.JAVA", "// x"));
    assert_eq!(upper, [("x".to_string(), place::COMMENT)]);
}

#[test]
fn the_version_follows_the_languages() {
    let one = IdIndexer::new(vec![java()]);
    let same = IdIndexer::new(vec![java()]);
    let mut changed = java();
    changed.syntax.escape = None;
    let other = IdIndexer::new(vec![changed]);
    let none = IdIndexer::new(Vec::new());
    assert_eq!(one.version(), same.version());
    assert_ne!(one.version(), other.version());
    assert_ne!(one.version(), none.version());
}

#[test]
fn files_with_an_id_are_found_by_place() {
    let dir = tempfile::tempdir().expect("temp");
    let mut indexes = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    assert!(
        files_with_id(&indexes, "Foo", place::ANY)
            .expect("reads")
            .is_empty()
    );
    indexes
        .add(Arc::new(IdIndexer::new(vec![java()])))
        .expect("adds");
    let files = [
        ("A.java", "new Foo();"),
        ("B.java", "// Foo"),
        ("c.txt", "Foo"),
    ];
    for (at, (path, text)) in files.iter().enumerate() {
        indexes
            .index_file(&IndexInput {
                file: FileId::new(at as u32),
                path: Path::new(path),
                content: text.as_bytes(),
            })
            .expect("indexes");
    }
    let ids = |places: u8| -> Vec<(u32, u8)> {
        files_with_id(&indexes, "Foo", places)
            .expect("reads")
            .into_iter()
            .map(|(file, found)| (file.raw(), found))
            .collect()
    };
    assert_eq!(ids(place::CODE), [(0, place::CODE)]);
    assert_eq!(
        ids(place::CODE | place::TEXT),
        [(0, place::CODE), (2, place::TEXT)]
    );
    assert_eq!(ids(place::ANY).len(), 3);
    assert!(
        files_with_id(&indexes, "foo", place::ANY)
            .expect("reads")
            .is_empty()
    );
}
