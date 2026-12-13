use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use devforge_base::PluginId;
use devforge_index::{Entries, SharedBuilder};
use serde_json::{Value, json};

use super::SharedMounts;
use crate::declared_indexes::{DeclaredIndexes, index_def};
use crate::documents::Documents;
use crate::indexing::Indexing;
use crate::sessions::Windows;
use crate::tasks::Tasks;
use crate::testing::FakeShell;

fn plugin() -> PluginId {
    PluginId::parse("org.example.demo").expect("valid id")
}

fn bundle(key: &str, versions: &[(String, u32)], name: &str) -> SharedBuilder {
    let mut builder = SharedBuilder::new(key, versions);
    let mut found = HashMap::new();
    for (id, _) in versions {
        found.insert(
            id.clone(),
            Entries::from([(name.as_bytes().to_vec(), vec![5])]),
        );
    }
    builder.add(&format!("jrt:/demo/{name}.class"), &found);
    builder
}

#[test]
fn bundles_mount_from_the_folder_or_after_a_fetch() {
    let dir = tempfile::tempdir().expect("temp");
    let mounts = SharedMounts::default();
    assert_eq!(
        mounts.location("jdk-1").expect_err("no folder").code(),
        "index.unavailable"
    );
    mounts.set_dir(dir.path().to_path_buf());
    assert_eq!(
        mounts.location("../x").expect_err("invalid").code(),
        "index.shared.key-invalid"
    );
    let root = Path::new("/project");
    assert!(
        !mounts.mount(root, "jdk-1").expect("no bundle"),
        "none to mount"
    );

    let fetched = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&fetched);
    mounts.set_fetch(move |key, dest| {
        counter.fetch_add(1, Ordering::SeqCst);
        if key == "jdk-1" {
            bundle(key, &[("demo.classes".into(), 1)], "Fetched").write(dest, "test")?;
            return Ok(true);
        }
        Ok(false)
    });
    assert!(mounts.mount(root, "jdk-1").expect("fetched"));
    assert_eq!(fetched.load(Ordering::SeqCst), 1);
    assert!(
        mounts
            .mount(Path::new("/other"), "jdk-1")
            .expect("loaded once")
    );
    assert_eq!(fetched.load(Ordering::SeqCst), 1, "a bundle read is shared");
    assert_eq!(mounts.mounted(root).len(), 1);
    assert!(!mounts.mount(root, "jdk-2").expect("none"));

    // A bundle that cannot be read, or that names another key, is deleted.
    let broken = mounts.location("jdk-3").expect("key");
    std::fs::write(&broken, b"broken").expect("write");
    assert!(!mounts.mount(root, "jdk-3").expect("unreadable"));
    assert!(!broken.exists());
    let foreign = mounts.location("jdk-4").expect("key");
    bundle("jdk-other", &[], "X")
        .write(&foreign, "test")
        .expect("write");
    assert!(!mounts.mount(root, "jdk-4").expect("foreign"));
    assert!(!foreign.exists());

    mounts.unmount(root, "jdk-1");
    assert!(mounts.mounted(root).is_empty());
}

#[test]
fn plugins_locate_mount_and_read_bundles_with_their_indexes() {
    let dir = tempfile::tempdir().expect("temp");
    let store = tempfile::tempdir().expect("temp");
    let declared = DeclaredIndexes::default();
    declared.shared().set_dir(dir.path().to_path_buf());
    declared
        .add(
            index_def(
                &plugin(),
                &json!({ "id": "demo.classes", "version": 1, "files": ["*.java"],
                         "key": { "regex": "class (\\w+)", "group": 1 } }),
            )
            .expect("valid"),
        )
        .expect("adds");
    let indexing = Indexing::new(
        Arc::new(FakeShell::default()),
        Arc::new(Tasks::new()),
        Arc::new(Windows::default()),
        Arc::new(Documents::new().expect("documents")),
    );
    indexing.set_root(store.path().to_path_buf());
    let request =
        |method: &str, params: Value| declared.plugin_request(&indexing, &plugin(), method, params);

    let located = request("index/shared/locate", json!({ "key": "lib-1" })).expect("locates");
    assert_eq!(located["present"], json!(false));
    let versions: Vec<(String, u32)> =
        serde_json::from_value::<HashMap<String, u32>>(located["versions"].clone())
            .expect("versions")
            .into_iter()
            .collect();
    assert_eq!(versions.len(), 1);
    let path = located["path"].as_str().expect("path").to_string();
    bundle("lib-1", &versions, "Library")
        .write(Path::new(&path), "test")
        .expect("write");
    assert_eq!(
        request("index/shared/locate", json!({ "key": "lib-1" })).expect("locates")["present"],
        json!(true)
    );

    let mounted = request(
        "index/shared/mount",
        json!({ "root": "/p", "key": "lib-1" }),
    )
    .expect("mounts");
    assert_eq!(mounted, json!({ "mounted": true }));
    let got = request(
        "index/get",
        json!({ "root": "/p", "index": "demo.classes", "key": "Library" }),
    )
    .expect("gets");
    assert_eq!(
        got["files"],
        json!([{ "path": "jrt:/demo/Library.class", "offsets": [5] }])
    );
    let keys = request(
        "index/keys",
        json!({ "root": "/p", "index": "demo.classes", "prefix": "Lib" }),
    )
    .expect("keys");
    assert_eq!(keys["keys"], json!(["Library"]));
    let elsewhere = request(
        "index/keys",
        json!({ "root": "/q", "index": "demo.classes", "prefix": "" }),
    )
    .expect("keys");
    assert_eq!(elsewhere["keys"], json!([]), "mounted in one project only");

    let invalid = request("index/shared/mount", json!({ "root": "/p", "key": "a/b" }))
        .expect_err("invalid key");
    assert_eq!(invalid.code(), "index.shared.key-invalid");
}

#[test]
fn a_bundles_relative_paths_resolve_against_the_base_it_was_mounted_with() {
    let dir = tempfile::tempdir().expect("temp");
    let mounts = SharedMounts::default();
    mounts.set_dir(dir.path().to_path_buf());
    let location = mounts.location("jdk-9").expect("location");
    bundle("jdk-9", &[("demo.classes".into(), 1)], "A")
        .write(&location, "test")
        .expect("write");
    let root = Path::new("/project");
    assert!(mounts.mount(root, "jdk-9").expect("mounted"));
    let bundle = mounts.mounted(root).pop().expect("bundle");
    assert_eq!(
        mounts.resolve(root, &bundle, "jrt:lib/modules!/java.base/A.class"),
        "jrt:lib/modules!/java.base/A.class",
        "without a base the path stays"
    );
    mounts.set_base(root, "jdk-9", Path::new("/jdks/21/"));
    assert_eq!(
        mounts.resolve(root, &bundle, "jrt:lib/modules!/java.base/A.class"),
        "jrt:///jdks/21/lib/modules!/java.base/A.class"
    );
    assert_eq!(
        mounts.resolve(root, &bundle, "src/A.java"),
        "/jdks/21/src/A.java"
    );
    assert_eq!(
        mounts.resolve(Path::new("/other"), &bundle, "src/A.java"),
        "src/A.java",
        "the base is the mount's, project by project"
    );
}
