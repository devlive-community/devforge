use std::sync::Arc;

use devforge_base::PluginId;
use devforge_vfs::{Vfs, VfsPath};
use serde_json::json;

use super::{FileSystems, file_system};

fn plugin() -> PluginId {
    PluginId::parse("com.example.decompiler").expect("id")
}

fn systems() -> (Arc<Vfs>, FileSystems) {
    let vfs = Arc::new(Vfs::new());
    let systems = FileSystems::new(Arc::clone(&vfs));
    systems
        .add(
            file_system(
                &plugin(),
                &json!({ "scheme": "decompiled", "impl": "d", "opens": ["*.class"], "extension": "java" }),
            )
            .expect("def"),
        )
        .expect("add");
    (vfs, systems)
}

#[test]
fn files_of_a_contributed_scheme_are_read_through_the_plugins_code() {
    let (vfs, systems) = systems();
    systems.set_caller(|plugin, implementation, method, args, _timeout| {
        assert_eq!(plugin, &plugin_id());
        assert_eq!((implementation, method), ("d", "read"));
        Ok(json!({ "text": format!("// {}", args["path"].as_str().unwrap_or_default()) }))
    });
    let path = VfsPath::parse("decompiled:///jar/libs/a.jar!/org/A.java").expect("path");
    let text = vfs.read(&path).expect("read");
    assert_eq!(
        String::from_utf8_lossy(&text),
        "// decompiled:///jar/libs/a.jar!/org/A.java"
    );
    assert!(vfs.metadata(&path).expect("metadata").readonly);
    systems.remove_plugin(&plugin());
    assert!(
        vfs.read(&path).is_err(),
        "a plugin gone takes its scheme with it"
    );
}

fn plugin_id() -> PluginId {
    plugin()
}

#[test]
fn files_named_as_a_scheme_opens_open_through_it() {
    let (_vfs, systems) = systems();
    let class = VfsPath::parse("jar:///libs/a.jar!/org/A.class").expect("path");
    assert_eq!(
        systems.opened_as(&class).map(|p| p.to_string()).as_deref(),
        Some("decompiled:///jar/libs/a.jar!/org/A.java")
    );
    let local = VfsPath::parse("file:///p/target/classes/B.class").expect("path");
    assert_eq!(
        systems.opened_as(&local).map(|p| p.to_string()).as_deref(),
        Some("decompiled:///file/p/target/classes/B.java")
    );
    let source = VfsPath::parse("file:///p/src/B.java").expect("path");
    assert_eq!(systems.opened_as(&source), None);
}

#[test]
fn contributions_are_checked() {
    let bad = |payload| file_system(&plugin(), &payload).is_err();
    assert!(
        bad(json!({ "scheme": "file", "impl": "d" })),
        "the core's own scheme"
    );
    assert!(bad(json!({ "scheme": "Bad", "impl": "d" })));
    assert!(bad(json!({ "scheme": "x", "impl": "" })));
    assert!(bad(
        json!({ "scheme": "x", "impl": "d", "extension": ".java" })
    ));
    let (_vfs, systems) = systems();
    let other = PluginId::parse("com.example.other").expect("id");
    let taken = systems
        .add(file_system(&other, &json!({ "scheme": "decompiled", "impl": "x" })).expect("def"))
        .expect_err("taken");
    assert_eq!(taken.code(), "vfs.scheme.taken");
}

#[test]
fn a_file_lists_the_views_of_it_when_there_are_several() {
    let vfs = Arc::new(Vfs::new());
    let systems = FileSystems::new(vfs);
    let def = |payload| file_system(&plugin(), &payload).expect("def");
    systems
        .add(def(json!({
            "scheme": "decompiled", "impl": "d", "opens": ["*.class"], "extension": "java",
            "title": "view.source",
        })))
        .expect("source");
    let source = VfsPath::parse("decompiled:///jar/a.jar!/org/A.java").expect("path");
    assert!(
        systems.views_of(&source).is_empty(),
        "one way to show it is no choice"
    );
    systems
        .add(def(json!({
            "scheme": "bytecode", "impl": "b", "extension": "class",
            "title": "view.bytecode", "views": "decompiled",
        })))
        .expect("bytecode");
    let views: Vec<(String, String)> = systems
        .views_of(&source)
        .into_iter()
        .map(|view| (view.title, view.path))
        .collect();
    let expected = [
        (
            "view.source".to_string(),
            "decompiled:///jar/a.jar!/org/A.java".to_string(),
        ),
        (
            "view.bytecode".to_string(),
            "bytecode:///jar/a.jar!/org/A.class".to_string(),
        ),
    ];
    assert_eq!(views, expected);
    let bytecode = VfsPath::parse("bytecode:///jar/a.jar!/org/A.class").expect("path");
    assert_eq!(
        systems.views_of(&bytecode).len(),
        2,
        "the view lists the same ones"
    );
    assert!(
        file_system(
            &plugin(),
            &json!({ "scheme": "x", "impl": "b", "views": "decompiled" })
        )
        .is_err(),
        "a view needs a title"
    );
}
