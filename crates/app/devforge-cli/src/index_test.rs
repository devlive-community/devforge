use std::cell::RefCell;
use std::path::Path;

use serde_json::{Value, json};

use super::{Built, build, builder, versions};

const MANIFEST: &str = r#"schema = 1

[plugin]
id = "org.example.lang"
name = "Lang"
version = "0.1.0"
runtime = "process"
entry = "bin/lang"

[compatibility]
platform = ">=0.1.0"

[[extensions."org.devlive.devforge.platform.stubIndex"]]
id = "lang"
impl = "stubs"
version = 2
files = ["*.lang"]
indexes = ["lang.classes", "lang.members"]

[[extensions."org.devlive.devforge.platform.sharedIndex"]]
kind = "sdk"
impl = "stubs"
"#;

fn install(root: &Path) {
    let dir = root.join("org.example.lang");
    std::fs::create_dir_all(&dir).expect("dir");
    std::fs::write(dir.join("plugin.toml"), MANIFEST).expect("manifest");
}

#[test]
fn the_plugin_building_a_kind_is_called_with_its_index_versions() {
    let root = tempfile::tempdir().expect("temp");
    let out = tempfile::tempdir().expect("temp");
    install(root.path());
    let called = RefCell::new(None::<(String, Value)>);
    let built = build(
        &[root.path().to_path_buf()],
        "sdk",
        Path::new("."),
        &out.path().join("bundles"),
        &|found, args| {
            *called.borrow_mut() = Some((found.implementation.clone(), args.clone()));
            Ok(json!({ "key": "sdk-1", "path": "/x/sdk-1.dfsi", "files": 3 }))
        },
    )
    .expect("builds");
    assert_eq!(
        built,
        Built {
            key: "sdk-1".into(),
            path: "/x/sdk-1.dfsi".into(),
            files: 3
        }
    );
    let (implementation, args) = called.into_inner().expect("called");
    assert_eq!(implementation, "stubs");
    assert_eq!(args["kind"], json!("sdk"));
    assert!(Path::new(args["input"].as_str().expect("input")).is_absolute());
    assert!(out.path().join("bundles").is_dir(), "the folder is made");

    // The versions are the IDE's: of the version given and the whole declaration.
    let installed = devforge_plugin_manager::scan_installed(
        &devforge_plugin_manager::PluginDirs::new(root.path().to_path_buf()),
    )
    .expect("scan");
    let payload = &installed.plugins[0].manifest.extensions[super::STUB_INDEX_POINT][0];
    let expected =
        devforge_index::contribution_version(2, &serde_json::to_vec(payload).expect("json"));
    assert_eq!(
        args["versions"],
        json!({ "lang.classes": expected, "lang.members": expected })
    );
    assert_eq!(versions(&installed.plugins[0]).len(), 2);
}

#[test]
fn a_kind_no_plugin_builds_is_refused() {
    let root = tempfile::tempdir().expect("temp");
    install(root.path());
    let installed = devforge_plugin_manager::scan_installed(
        &devforge_plugin_manager::PluginDirs::new(root.path().to_path_buf()),
    )
    .expect("scan");
    assert_eq!(
        builder(&installed.plugins, "maven")
            .expect_err("none")
            .code(),
        "index.shared.no-builder"
    );
    let error = build(
        &[root.path().to_path_buf()],
        "maven",
        Path::new("."),
        root.path(),
        &|_, _| Ok(Value::Null),
    )
    .expect_err("none");
    assert_eq!(error.code(), "index.shared.no-builder");

    let answer = build(
        &[root.path().to_path_buf()],
        "sdk",
        Path::new("."),
        root.path(),
        &|_, _| Ok(json!({ "nothing": true })),
    )
    .expect_err("bad answer");
    assert_eq!(answer.code(), "index.shared.answer-invalid");
}
