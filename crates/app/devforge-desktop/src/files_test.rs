use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::{Files, Kind};
use crate::documents::{Change, Documents};
use crate::file_templates::{FileTemplates, TemplateSet, template_def};
use crate::testing::{FakeShell, projects};
use crate::workspace::Workspaces;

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
    let root = devforge_base::path::canonical(temp.path()).expect("canonical");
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
    let templates: Arc<FileTemplates> = Arc::default();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.java"
name = "java.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    let came = [
        serde_json::json!({
            "id": "class",
            "text": "java.template.class",
            "extension": "java",
            "body": "#if ($PACKAGE$)package $PACKAGE$;\n\n#endclass $NAME$ {\n    $END$\n}\n"
        }),
        serde_json::json!({ "id": "rust", "text": "t", "file": ".gitignore", "append": true, "body": "# Rust\ntarget/\n*.pdb\n" }),
        serde_json::json!({ "id": "mac", "text": "t", "file": ".gitignore", "append": true, "body": "# System\n.DS_Store\n*.pdb\n" }),
        serde_json::json!({ "id": "test", "text": "t", "file": "$NAME$_test.go", "body": "package $FOLDER$\n" }),
    ];
    let came = came
        .iter()
        .map(|one| template_def(&manifest, one).expect("template"));
    let set = TemplateSet::of(manifest.id(), came.collect());
    let menus = devforge_core::MenuRegistry::new();
    templates
        .add(
            "java.fileTemplates".into(),
            set,
            &serde_json::json!([]),
            &menus,
        )
        .expect("taken");
    let languages = Arc::new(crate::languages::Languages::default());
    let java =
        serde_json::json!({ "id": "java", "extensions": [".java"], "sourceFolders": ["java"] });
    let plugin = devforge_base::PluginId::parse("com.example.java").expect("id");
    languages.add(crate::languages::language_def(&plugin, &java).expect("java"));
    let files = Files::new(
        Arc::new(projects(&shell)),
        Arc::clone(&documents),
        templates,
        Arc::new(Workspaces::new(None).expect("workspaces")),
        languages,
    );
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

#[test]
fn templates_make_files_with_their_package_and_name() {
    let f = fixture();
    fs::create_dir_all(f.root.join("src/main/java/com")).expect("folders");
    let made = f
        .files
        .create_from_template(
            WINDOW,
            &f.root.join("src/main/java/com"),
            "shop/Cart",
            "com.example.java.fileTemplate.class",
        )
        .expect("made");
    assert_eq!(made.path, f.root.join("src/main/java/com/shop/Cart.java"));
    assert_eq!(
        fs::read_to_string(&made.path).expect("read"),
        "package com.shop;\n\nclass Cart {\n    \n}\n"
    );
    assert_eq!((made.line, made.column), (3, 4));
    assert_eq!(
        f.files
            .create_from_template(WINDOW, &f.root, "X", "nope")
            .expect_err("unknown")
            .code(),
        "files.template-unknown"
    );
}

#[test]
fn templates_name_their_files_and_add_to_lists_of_what_is_left_out() {
    let f = fixture();
    let make = |parent: &Path, name: &str, template: &str| {
        let template = format!("com.example.java.fileTemplate.{template}");
        let made = f
            .files
            .create_from_template(WINDOW, parent, name, &template);
        made.map(|made| made.path)
    };
    let read = |path: &Path| fs::read_to_string(path).expect("read");
    let app = f.root.join("src/app");
    let test = make(&app, "cart", "test").expect("test");
    assert_eq!(test, app.join("cart_test.go"));
    assert_eq!(read(&test), "package app\n");
    assert_eq!(
        make(&app, "my/shop_test.go", "test").expect("test"),
        app.join("my/shop_test.go")
    );

    let ignore = make(&f.root, "", "rust").expect("made");
    assert_eq!(read(&ignore), "# Rust\ntarget/\n*.pdb\n");
    make(&f.root, "", "mac").expect("added to");
    let both = "# Rust\ntarget/\n*.pdb\n\n# System\n.DS_Store\n";
    assert_eq!(read(&ignore), both);
    // Nothing is missing any more.
    make(&f.root, "", "mac").expect("left as it is");
    assert_eq!(read(&ignore), both);

    // What was typed there and is not saved yet stays.
    let opened = f.documents.open(WINDOW, &ignore).expect("open");
    f.documents
        .replace_text(opened.id, opened.version, "mine/\n")
        .expect("typed");
    make(&f.root, "", "rust").expect("added to");
    assert_eq!(read(&ignore), "mine/\n\n# Rust\ntarget/\n*.pdb\n");
}

#[test]
fn pictures_of_the_project_alone_are_shown() {
    let f = fixture();
    let inside = f.root.join("logo.PNG");
    std::fs::write(&inside, [1, 2, 3]).expect("write");
    let (media, bytes) = f.files.image(WINDOW, &inside).expect("image");
    assert_eq!((media, bytes), ("image/png", vec![1, 2, 3]));

    let elsewhere = tempfile::tempdir().expect("temp");
    let outside = elsewhere.path().join("outside.png");
    std::fs::write(&outside, [1]).expect("write");
    let code = |path: &Path| {
        f.files
            .image(WINDOW, path)
            .expect_err("refused")
            .code()
            .to_string()
    };
    assert_eq!(code(&outside), "files.outside-project");
    assert_eq!(
        code(Path::new("//server/share/a.png")),
        "files.outside-project"
    );
    assert_eq!(code(&f.root.join("README.md")), "files.not-an-image");
}

#[test]
fn a_picture_for_a_document_is_saved_beside_it() {
    let f = fixture();
    let readme = f.root.join("README.md");
    let save = |document: &Path, name: &str| f.files.save_picture(WINDOW, document, name, &[1, 2]);
    assert_eq!(
        save(&readme, "image.png").expect("save"),
        "images/README.png"
    );
    assert_eq!(
        save(&readme, "image.png").expect("save"),
        "images/README-2.png"
    );
    assert_eq!(
        save(&readme, "My Cat.jpg").expect("save"),
        "images/My Cat.jpg"
    );
    assert_eq!(
        std::fs::read(f.root.join("images/README.png")).expect("read"),
        [1, 2]
    );
    // Where the others are.
    std::fs::create_dir_all(f.root.join("docs/assets")).expect("folder");
    let guide = f.root.join("docs/guide.md");
    std::fs::write(&guide, "").expect("write");
    assert_eq!(save(&guide, "image.gif").expect("save"), "assets/guide.gif");
    let code = |name: &str| save(&guide, name).expect_err("refused").code().to_string();
    assert_eq!(code("run.sh"), "files.picture-invalid");
    assert_eq!(code("../../x.png"), "file.name-invalid");
}

#[test]
fn copies_go_into_a_folder_under_names_of_their_own() {
    let f = fixture();
    let readme = f.root.join("README.md");
    let copied = f
        .files
        .copy_to(WINDOW, &[readme.clone(), f.root.join("src/app")], &f.root)
        .expect("copy");
    assert_eq!(copied, [f.root.join("README-copy.md"), f.root.join("app")]);
    assert_eq!(
        fs::read_to_string(f.root.join("app/Main.java")).expect("read"),
        "class Main {}\n"
    );
    assert!(readme.exists() && f.root.join("src/app/Main.java").exists());
    let again = f
        .files
        .copy_to(WINDOW, &[readme], &f.root)
        .expect("copy again");
    assert_eq!(again, [f.root.join("README-copy-2.md")]);
}

#[test]
fn a_folder_is_not_copied_into_itself_nor_anything_beside_it() {
    let f = fixture();
    let error = f
        .files
        .copy_to(
            WINDOW,
            &[f.root.join("README.md"), f.root.join("src")],
            &f.root.join("src/app"),
        )
        .expect_err("into itself");
    assert_eq!(error.code(), "files.into-itself");
    assert!(!f.root.join("src/app/README.md").exists());
}
