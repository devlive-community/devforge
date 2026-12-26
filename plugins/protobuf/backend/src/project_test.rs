use super::*;

fn write(root: &Path, path: &str, text: &str) -> PathBuf {
    let path = root.join(path);
    std::fs::create_dir_all(path.parent().expect("folder")).expect("folders");
    std::fs::write(&path, text).expect("written");
    path
}

#[test]
fn a_file_sees_what_it_imports_and_what_that_passes_on() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    write(
        root,
        "api/proto/shop/a.proto",
        "import public \"shop/b.proto\";\nimport \"shop/c.proto\";\nmessage A {}",
    );
    write(root, "api/proto/shop/b.proto", "message B {}");
    write(root, "api/proto/shop/c.proto", "message C {}");
    write(root, "other/proto/shop/a.proto", "message Other {}");
    write(root, "target/proto/shop/a.proto", "message Built {}");
    let main = root.join("api/proto/main.proto");
    let text = "import \"shop/a.proto\";\nmessage Main {}";
    let world = Projects::default().world(Some(root), &main, text, &Texts::new());
    assert_eq!(world.files.len(), 5);
    let visible = world.visible(world.current());
    assert!(visible.complete);
    let names = Names::new(&visible.files);
    let mut known: Vec<&str> = names.iter().map(|f| f.item().full.as_str()).collect();
    known.sort_unstable();
    assert_eq!(
        known,
        ["A", "B", "Main"],
        "the nearest file of the name, not what it keeps to itself"
    );
    assert_eq!(
        world.import_path(&root.join("api/proto/shop/c.proto")),
        "shop/c.proto"
    );
}

#[test]
fn an_import_is_named_from_the_folder_of_the_package() {
    let dir = tempfile::tempdir().expect("dir");
    let root = dir.path();
    let money = write(root, "idl/shop/v1/money.proto", "package shop.v1;");
    let plain = write(root, "src/main/proto/plain.proto", "");
    let other = write(root, "other.proto", "");
    let world = Projects::default().world(Some(root), &root.join("x.proto"), "", &Texts::new());
    assert_eq!(world.import_path(&money), "shop/v1/money.proto");
    assert_eq!(world.import_path(&plain), "plain.proto");
    assert_eq!(world.import_path(&other), "other.proto");
}

#[test]
fn a_changed_file_is_read_again_and_an_unsaved_one_as_the_editor_has_it() {
    let dir = tempfile::tempdir().expect("dir");
    let a = write(dir.path(), "a.proto", "message A {}");
    let projects = Projects::default();
    let main = dir.path().join("main.proto");
    let names = |unsaved: &Texts| -> Vec<String> {
        let world = projects.world(Some(dir.path()), &main, "", unsaved);
        world.files[1]
            .file
            .items
            .iter()
            .map(|i| i.full.clone())
            .collect()
    };
    assert_eq!(names(&Texts::new()), ["A"]);
    std::fs::write(&a, "message Longer {}").expect("written");
    assert_eq!(names(&Texts::new()), ["Longer"]);
    assert_eq!(
        names(&Texts::from([(a, "message Typed {}".to_string())])),
        ["Typed"]
    );
}

#[test]
fn every_part_of_a_written_name_stands_for_something() {
    let text = ".shop.Order.Line";
    let all = Span {
        start: 0,
        end: text.len(),
    };
    let found: Vec<(&str, String)> = parts(text, all, "shop.Order.Line")
        .into_iter()
        .map(|(span, full)| (span.of(text), full))
        .collect();
    assert_eq!(
        found,
        [
            ("Line", "shop.Order.Line".to_string()),
            ("Order", "shop.Order".into()),
            ("shop", "shop".into())
        ]
    );
}
