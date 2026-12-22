use std::path::PathBuf;

use serde_json::json;

use super::{declares_main, jdks, main_classes, modules, package_of, places, produce};
use crate::detect::{FoundJdk, Source};

#[test]
fn main_methods_are_told_from_look_alikes() {
    assert!(declares_main(
        "class A { public static void main(String[] args) {} }"
    ));
    assert!(declares_main(
        "class A {\n  static void\n main (String... a) {}\n}"
    ));
    assert!(
        declares_main("void main() { System.out.println(1); }"),
        "an instance main"
    );
    assert!(!declares_main("class A { void mainly() {} }"));
    assert!(!declares_main("class A { void avoid(); int voidmain(); }"));
    assert!(!declares_main(
        "class A { // static void main(String[] a)\n }"
    ));
    assert!(!declares_main("class A { /* void main( */ }"));
    assert!(!declares_main("class A { String s = \"void main(\"; }"));
}

#[test]
fn packages_are_read_past_comments_and_annotations() {
    assert_eq!(
        package_of("package com.example.app;\nclass A {}").as_deref(),
        Some("com.example.app")
    );
    assert_eq!(
        package_of("/* license */\n// note\n@Deprecated(since = \"1\")\npackage  a . b ;")
            .as_deref(),
        Some("a.b")
    );
    assert_eq!(package_of("class A {}"), None);
    assert_eq!(package_of("packaged = 1;"), None);
}

#[test]
fn main_classes_and_modules_come_from_the_java_modules_main_sources() {
    let dir = tempfile::tempdir().expect("temp");
    let main = dir.path().join("app/src/main/java");
    let test = dir.path().join("app/src/test/java");
    std::fs::create_dir_all(main.join("com/example")).expect("dirs");
    std::fs::create_dir_all(&test).expect("dirs");
    std::fs::write(
        main.join("com/example/App.java"),
        "package com.example;\npublic class App { public static void main(String[] a) {} }",
    )
    .expect("write");
    std::fs::write(
        main.join("com/example/Service.java"),
        "package com.example;\nclass Service {}",
    )
    .expect("write");
    std::fs::write(main.join("Tool.java"), "void main() {}").expect("write");
    std::fs::write(
        test.join("Check.java"),
        "class Check { static void main(String[] a) {} }",
    )
    .expect("write");
    let url = |path: &PathBuf| format!("file://{}", path.display());
    let model = json!({ "modules": {
        "app": { "kind": "java", "contentRoots": [{ "sourceRoots": [
            { "kind": "main", "path": url(&main) },
            { "kind": "test", "path": url(&test) },
        ]}]},
        "web": { "kind": "node", "contentRoots": [] },
    }});
    assert_eq!(
        main_classes(&model),
        [
            json!({ "value": "Tool", "detail": "app" }),
            json!({ "value": "com.example.App", "detail": "app" }),
        ]
    );
    assert_eq!(modules(&model), [json!({ "value": "app" })]);
}

#[test]
fn jdks_are_offered_by_folder_with_vendor_and_version() {
    let jdk = FoundJdk {
        kind: "jdk",
        vendor: Some("Temurin".into()),
        version: "21.0.2".into(),
        arch: "aarch64".into(),
        home: PathBuf::from("/jdks/21"),
        source: Source::Detected { how: "test".into() },
        features: Vec::new(),
        executables: Default::default(),
    };
    assert_eq!(
        jdks(&[jdk]),
        [json!({ "value": "/jdks/21", "detail": "Temurin 21.0.2" })]
    );
}

#[test]
fn a_class_with_a_main_method_makes_an_application_configuration() {
    let main = "package com.shop;\n\npublic class App {\n    public static void main(String[] args) {}\n}\n";
    assert_eq!(
        produce(
            std::path::Path::new("/w/src/main/java/com/shop/App.java"),
            main
        ),
        Some(json!({ "name": "App", "options": { "mainClass": "com.shop.App" } }))
    );
    assert_eq!(
        produce(
            std::path::Path::new("/w/App.java"),
            "class App { void run() {} }"
        ),
        None
    );
    assert_eq!(produce(std::path::Path::new("/w/notes.txt"), main), None);
}

#[test]
fn the_class_and_its_main_method_are_the_lines_that_run() {
    let source = "/*\n * class App {}\n */\npackage a;\n\n// void main()\npublic class App {\n    Class<?> c = App.class;\n\n    public static void main(String[] args) {}\n}\n";
    let app = std::path::Path::new("/w/App.java");
    assert_eq!(
        places(app, source),
        [
            json!({ "line": 6, "name": "App" }),
            json!({ "line": 9, "name": "App" }),
        ]
    );
    assert_eq!(
        places(app, "void main() {}"),
        [json!({ "line": 0, "name": "App" })]
    );
    assert!(places(app, "class App {}").is_empty());
}
