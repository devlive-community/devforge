use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use crate::documents::{Change, Documents};

use super::Scratches;
use crate::testing::FakeShell;

fn scratches() -> (tempfile::TempDir, PathBuf, Arc<Documents>, Scratches) {
    let home = tempfile::tempdir().expect("home");
    let dir = home.path().join("scratches");
    let documents = Arc::new(Documents::new().expect("documents"));
    let shell = Arc::new(FakeShell::default());
    let scratches = Scratches::new(Arc::clone(&documents), shell);
    scratches.set_dir(dir.clone());
    (home, dir, documents, scratches)
}

#[test]
fn files_get_free_names_and_are_listed_with_their_first_line() {
    let (_home, dir, _, scratches) = scratches();
    assert!(scratches.list().expect("none").is_empty());
    let first = scratches.create("sql").expect("first");
    assert_eq!(first, dir.join("scratch.sql"));
    assert_eq!(
        scratches.create(".sql").expect("second"),
        dir.join("scratch_2.sql")
    );
    fs::write(&first, "\n  select 1;\nselect 2;\n").expect("write");
    let listed = scratches.list().expect("list");
    assert_eq!(listed.len(), 2);
    let first = listed.iter().find(|s| s.name == "scratch.sql");
    assert_eq!(first.expect("first").preview, "select 1;");
}

#[test]
fn an_ending_that_leads_elsewhere_is_refused() {
    let (_home, dir, _, scratches) = scratches();
    for bad in ["", ".", "../x", "a/b", "a b"] {
        let error = scratches.create(bad).expect_err(bad);
        assert_eq!(error.code(), "scratches.extension-invalid");
    }
    assert!(!dir.exists());
}

#[test]
fn only_scratch_files_without_unsaved_changes_are_deleted() {
    let (home, _, documents, scratches) = scratches();
    let other = home.path().join("other.txt");
    fs::write(&other, "x").expect("other");
    for path in [&other, &home.path().join("scratches/../other.txt")] {
        let error = scratches.delete(path).expect_err("not a scratch file");
        assert_eq!(error.code(), "scratches.unknown");
    }
    let path = scratches.create("txt").expect("create");
    let open = documents.open("main", &path).expect("open");
    let change = Change {
        from: 0,
        to: 0,
        insert: "x".into(),
    };
    documents
        .edit("main", open.id, open.version, &[change], None)
        .expect("edit");
    let error = scratches.delete(&path).expect_err("unsaved");
    assert_eq!(error.code(), "files.unsaved");
    documents.save(open.id).expect("save");
    scratches.delete(&path).expect("delete");
    assert!(!path.exists());
}
