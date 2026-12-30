use super::*;

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("a folder");
    for (path, text) in files {
        let path = dir.path().join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(path, text).expect("written");
    }
    dir
}

const PACKAGE: &str = "[package]\nname = \"shop\"\n";

#[test]
fn files_are_part_of_targets() {
    let dir = project(&[
        ("Cargo.toml", "[workspace]\nmembers = [\"shop\"]\n"),
        (
            "shop/Cargo.toml",
            "[package]\nname = \"shop\"\n[[bin]]\nname = \"tool\"\npath = \"tools/t.rs\"\n",
        ),
        ("shop/src/lib.rs", "mod order;\n"),
        ("shop/src/main.rs", "mod args;\n"),
        ("shop/src/order/mod.rs", "mod line;\n"),
        ("shop/src/order/line.rs", "#[test]\nfn one() {}\n"),
        ("shop/src/args.rs", "mod tests { #[test]\nfn two() {} }\n"),
        ("shop/src/lost.rs", ""),
        ("shop/src/bin/other/main.rs", ""),
        ("shop/tests/api.rs", "mod common;\n"),
        ("shop/tests/common/mod.rs", ""),
        ("shop/tools/t.rs", ""),
        ("shop/build.rs", ""),
    ]);
    let root = dir.path();
    let told = |path: &str| {
        let place = place(root, &root.join(path))?;
        assert_eq!(place.package.name, "shop");
        assert_eq!(place.package.workspace, root);
        Some((place.target.flags(), place.modules.join("::")))
    };
    let of = |flags: &str, modules: &str| Some((flags.to_string(), modules.to_string()));
    assert_eq!(told("shop/src/lib.rs"), of("--lib", ""));
    assert_eq!(told("shop/src/main.rs"), of("--bin shop", ""));
    assert_eq!(told("shop/src/order/line.rs"), of("--lib", "order::line"));
    assert_eq!(told("shop/src/order/mod.rs"), of("--lib", "order"));
    assert_eq!(told("shop/src/args.rs"), of("--bin shop", "args"));
    assert_eq!(told("shop/src/bin/other/main.rs"), of("--bin other", ""));
    assert_eq!(told("shop/tests/api.rs"), of("--test api", ""));
    assert_eq!(told("shop/tests/common/mod.rs"), of("--test api", "common"));
    assert_eq!(told("shop/tools/t.rs"), of("--bin tool", ""));
    for none in ["shop/src/lost.rs", "shop/build.rs", "shop/Cargo.toml"] {
        assert_eq!(told(none), None, "{none}");
    }

    let found = |file: &str, name| test(&root.join(file), name);
    let line = root.join("shop/src/order/line.rs");
    assert_eq!(
        found("shop/src/lib.rs", "order::line::one"),
        Some((line, 1))
    );
    let args = root.join("shop/src/args.rs");
    assert_eq!(
        found("shop/src/main.rs", "args::tests::two"),
        Some((args, 1))
    );
    assert_eq!(found("shop/src/lib.rs", "order::gone"), None);
}

#[test]
fn a_package_alone_is_its_own_workspace() {
    let dir = project(&[("Cargo.toml", PACKAGE), ("src/main.rs", "")]);
    let place = place(dir.path(), &dir.path().join("src/main.rs")).expect("a place");
    assert_eq!(place.package.workspace, dir.path());
    // What is above the project does not count.
    assert_eq!(
        super::place(&dir.path().join("src"), &dir.path().join("src/main.rs")),
        None
    );
}

#[test]
fn modules_are_found_where_their_paths_say() {
    let held = "#[cfg(test)]\n#[path = \"order_test.rs\"]\nmod tests;\n";
    let dir = project(&[
        ("Cargo.toml", PACKAGE),
        ("src/lib.rs", "mod order;\nmod outer { mod inner; }\n"),
        ("src/order.rs", held),
        (
            "src/order_test.rs",
            "use super::*;\n#[test]\nfn adds() {}\n",
        ),
        (
            "src/outer/inner.rs",
            "#[rstest]\n#[case(1)]\nfn many() {}\n",
        ),
        ("src/lost_test.rs", "#[test]\nfn one() {}\n"),
    ]);
    let root = dir.path();
    let told = |path: &str| Some(place(root, &root.join(path))?.modules.join("::"));
    assert_eq!(told("src/order_test.rs").as_deref(), Some("order::tests"));
    assert_eq!(told("src/outer/inner.rs").as_deref(), Some("outer::inner"));
    assert_eq!(told("src/lost_test.rs"), None);

    let lib = root.join("src/lib.rs");
    assert_eq!(
        test(&lib, "order::tests::adds"),
        Some((root.join("src/order_test.rs"), 2))
    );
    assert_eq!(
        test(&lib, "outer::inner::many::case_1"),
        Some((root.join("src/outer/inner.rs"), 2))
    );
    let order = root.join("src/order.rs");
    assert_eq!(
        suites(&order, &source::read(held)),
        [(2, "tests".to_string())]
    );
}
