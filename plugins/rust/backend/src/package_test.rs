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
