use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use super::{Files, Kind};
use crate::documents::{Change, Documents};
use crate::testing::{FakeShell, projects};

const WINDOW: &str = "project-1";

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    shell: Arc<FakeShell>,
    documents: Arc<Documents>,
    files: Files,
}

fn fixture() -> Fixture {
    let temp = tempfile::tempdir().expect("temp");
    let root = temp.path().canonicalize().expect("canonical");
    fs::create_dir_all(root.join("src/app")).expect("folders");
    fs::write(root.join("src/app/Main.java"), "class Main {}\n").expect("write");
    fs::write(root.join("README.md"), "# readme\n").expect("write");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert(WINDOW.into(), root.clone());
    let documents = Arc::new(Documents::new().expect("documents"));
    let files = Files::new(Arc::new(projects(&shell)), Arc::clone(&documents));
    Fixture {
        _temp: temp,
        root,
        shell,
        documents,
        files,
    }
}

#[test]
fn files_and_folders_are_made_with_the_folders_before_them() {
    let f = fixture();
    let made = f
        .files
        .create(
            WINDOW,
            &f.root.join("src"),
            "lib/util/Strings.java",
            Kind::File,
        )
        .expect("file");
    assert_eq!(made, f.root.join("src/lib/util/Strings.java"));
    assert!(made.is_file());
    let folder = f
        .files
        .create(WINDOW, &f.root, "docs", Kind::Dir)
        .expect("dir");
    assert!(folder.is_dir());

    let code = |name: &str| {
        f.files
            .create(WINDOW, &f.root, name, Kind::File)
            .expect_err(name)
            .code()
            .to_string()
    };
    assert_eq!(code("README.md"), "file.exists");
    assert_eq!(code("../outside.txt"), "file.name-invalid");
    assert_eq!(code("a//b"), "file.name-invalid");
    assert_eq!(code("what?.txt"), "file.name-invalid");
    assert_eq!(
        f.files
            .create("project-2", &f.root, "x", Kind::File)
            .expect_err("no project")
            .code(),
        "files.no-project"
    );
    let elsewhere = tempfile::tempdir().expect("elsewhere");
    assert_eq!(
        f.files
            .create(WINDOW, elsewhere.path(), "x", Kind::File)
            .expect_err("outside")
            .code(),
        "files.outside-project"
    );
}

#[test]
fn renamed_and_moved_files_take_their_open_documents_along() {
    let f = fixture();
    let main = f.root.join("src/app/Main.java");
    let info = f.documents.open(WINDOW, &main).expect("open");
    f.documents
        .edit(
            WINDOW,
            info.id,
            info.version,
            &[Change {
                from: 0,
                to: 0,
                insert: "// edited\n".into(),
            }],
            None,
        )
        .expect("edit");

    // Moving its folder moves it; its unsaved edit goes along.
    let docs = f
        .files
        .create(WINDOW, &f.root, "docs", Kind::Dir)
        .expect("dir");
    let moved = f
        .files
        .move_to(WINDOW, &[f.root.join("src/app")], &f.root)
        .expect("move");
    assert_eq!(moved, [f.root.join("app")]);
    let now = f.documents.get(info.id).expect("document");
    assert_eq!(PathBuf::from(&now.path), f.root.join("app/Main.java"));
    assert!(now.text.starts_with("// edited"));

    let renamed = f
        .files
        .rename(WINDOW, &f.root.join("app/Main.java"), "Start.java")
        .expect("rename");
    assert_eq!(renamed, f.root.join("app/Start.java"));
    assert_eq!(
        PathBuf::from(f.documents.get(info.id).expect("document").path),
        renamed
    );

    let code = |error: devforge_base::Error| error.code().to_string();
    assert_eq!(
        code(f.files.rename(WINDOW, &renamed, "a/b").expect_err("nested")),
        "file.name-invalid"
    );
    assert_eq!(
        code(f.files.rename(WINDOW, &f.root, "x").expect_err("root")),
        "files.project-root"
    );
    assert_eq!(
        code(
            f.files
                .move_to(WINDOW, &[f.root.join("app")], &f.root.join("app"))
                .expect_err("itself")
        ),
        "files.into-itself"
    );
    assert_eq!(
        code(
            f.files
                .rename(WINDOW, &f.root.join("README.md"), "docs")
                .expect_err("taken")
        ),
        "file.exists"
    );
    assert!(docs.is_dir());
}

#[test]
fn files_go_to_the_trash_unless_their_changes_are_unsaved() {
    let f = fixture();
    let main = f.root.join("src/app/Main.java");
    let info = f.documents.open(WINDOW, &main).expect("open");
    f.documents
        .edit(
            WINDOW,
            info.id,
            info.version,
            &[Change {
                from: 0,
                to: 0,
                insert: "x".into(),
            }],
            None,
        )
        .expect("edit");
    assert_eq!(
        f.files
            .trash(WINDOW, &[f.root.join("src")])
            .expect_err("unsaved")
            .code(),
        "files.unsaved"
    );
    assert!(main.exists());

    f.files
        .trash(WINDOW, &[f.root.join("README.md")])
        .expect("trash");
    assert!(!f.root.join("README.md").exists());
    assert_eq!(
        *f.shell.trashed.lock().expect("trashed"),
        [f.root.join("README.md")]
    );
    assert_eq!(
        f.files
            .trash(WINDOW, std::slice::from_ref(&f.root))
            .expect_err("root")
            .code(),
        "files.project-root"
    );

    f.files.reveal(WINDOW, &main).expect("reveal");
    assert_eq!(*f.shell.revealed.lock().expect("revealed"), [main]);
}
