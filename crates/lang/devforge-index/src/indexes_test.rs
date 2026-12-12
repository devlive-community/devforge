use std::path::Path;
use std::sync::Arc;

use devforge_base::FileId;

use super::{FileIndexer, FileIndexes, IndexInput};
use crate::file_index::{Entries, Options};

/// Indexes the words of `.txt` files, each with the line it is first on.
struct Words;

impl FileIndexer for Words {
    fn id(&self) -> &str {
        "words"
    }

    fn version(&self) -> u32 {
        1
    }

    fn accepts(&self, path: &Path) -> bool {
        path.extension().is_some_and(|e| e == "txt")
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        let mut out = Entries::new();
        let text = String::from_utf8_lossy(input.content);
        for (line, words) in text.lines().enumerate() {
            for word in words.split_whitespace() {
                out.entry(word.as_bytes().to_vec())
                    .or_insert_with(|| (line as u32).to_le_bytes().to_vec());
            }
        }
        out
    }
}

/// Names files by their extension.
struct Extensions;

impl FileIndexer for Extensions {
    fn id(&self) -> &str {
        "extensions"
    }

    fn version(&self) -> u32 {
        1
    }

    fn reads_path(&self) -> bool {
        true
    }

    fn index(&self, input: &IndexInput<'_>) -> Entries {
        let extension = input
            .path
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_default();
        Entries::from([(extension.into_bytes(), Vec::new())])
    }
}

fn input<'a>(file: u32, path: &'a str, content: &'a str) -> IndexInput<'a> {
    IndexInput {
        file: FileId::new(file),
        path: Path::new(path),
        content: content.as_bytes(),
    }
}

fn holders(indexes: &FileIndexes, id: &str, key: &str) -> Vec<u32> {
    indexes
        .get(id, key.as_bytes())
        .expect("reads")
        .into_iter()
        .map(|(f, _)| f.raw())
        .collect()
}

#[test]
fn each_index_reads_the_files_it_takes() {
    let dir = tempfile::tempdir().expect("temp");
    let mut indexes = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    indexes.add(Arc::new(Words)).expect("adds");
    indexes.add(Arc::new(Extensions)).expect("adds");
    assert_eq!(indexes.needing_full_build(), ["words", "extensions"]);

    indexes
        .index_file(&input(1, "/p/a.txt", "hello world\nbye"))
        .expect("indexes");
    indexes
        .index_file(&input(2, "/p/b.rs", "hello"))
        .expect("indexes");
    assert_eq!(holders(&indexes, "words", "hello"), [1]);
    let bye = indexes.get("words", b"bye").expect("reads");
    assert_eq!(bye[0].1, 1u32.to_le_bytes());
    assert_eq!(holders(&indexes, "extensions", "rs"), [2]);

    // Renamed: the words index no longer takes it.
    indexes
        .index_file(&input(1, "/p/a.md", "hello"))
        .expect("indexes");
    assert!(holders(&indexes, "words", "hello").is_empty());
    assert_eq!(holders(&indexes, "extensions", "md"), [1]);

    indexes.remove_file(FileId::new(2)).expect("removes");
    assert!(holders(&indexes, "extensions", "rs").is_empty());
    indexes.flush().expect("flushes");

    let mut again = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    again.add(Arc::new(Words)).expect("adds");
    again.add(Arc::new(Extensions)).expect("adds");
    assert!(again.needing_full_build().is_empty());
    assert_eq!(holders(&again, "extensions", "md"), [1]);
}

#[test]
fn ids_are_checked_and_indexes_can_go() {
    struct Named(&'static str);
    impl FileIndexer for Named {
        fn id(&self) -> &str {
            self.0
        }
        fn version(&self) -> u32 {
            1
        }
        fn index(&self, _: &IndexInput<'_>) -> Entries {
            Entries::new()
        }
    }
    let dir = tempfile::tempdir().expect("temp");
    let mut indexes = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    for bad in ["", "../x", "A", ".hidden", "a/b"] {
        let error = indexes.add(Arc::new(Named(bad))).expect_err(bad);
        assert_eq!(error.code(), "index.id-invalid");
    }
    indexes.add(Arc::new(Named("todo"))).expect("adds");
    let error = indexes.add(Arc::new(Named("todo"))).expect_err("twice");
    assert_eq!(error.code(), "index.id-taken");
    assert!(dir.path().join("todo").is_dir());
    indexes.remove("todo", true).expect("removes");
    assert!(!dir.path().join("todo").exists());
    let error = indexes.get("todo", b"x").expect_err("gone");
    assert_eq!(error.code(), "index.unknown");
}

#[test]
fn a_content_read_before_is_not_read_again() {
    let dir = tempfile::tempdir().expect("temp");
    let mut indexes = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    indexes.add(Arc::new(Words)).expect("adds");
    indexes.add(Arc::new(Extensions)).expect("adds");
    let first = indexes
        .index_file(&input(1, "/p/a.txt", "same words"))
        .expect("indexes");
    assert_eq!(first, super::Indexed { read: 2, reused: 0 });
    // Another file of the same content: the words are taken as found; the extension index
    // reads paths, and this is another path.
    let second = indexes
        .index_file(&input(2, "/q/a.txt", "same words"))
        .expect("indexes");
    assert_eq!(second, super::Indexed { read: 1, reused: 1 });
    let unchanged = indexes
        .index_file(&input(2, "/q/a.txt", "same words"))
        .expect("indexes");
    assert_eq!(unchanged, super::Indexed { read: 0, reused: 2 });
    assert_eq!(holders(&indexes, "words", "same"), [1, 2]);
    indexes.flush().expect("flushes");

    // As after switching branches: the cache outlives the program.
    let mut again = FileIndexes::new(dir.path(), "0.1.0", Options::default());
    again.add(Arc::new(Words)).expect("adds");
    let third = again
        .index_file(&input(3, "/r/b.txt", "same words"))
        .expect("indexes");
    assert_eq!(third, super::Indexed { read: 0, reused: 1 });
    assert_eq!(holders(&again, "words", "words"), [1, 2, 3]);
}
