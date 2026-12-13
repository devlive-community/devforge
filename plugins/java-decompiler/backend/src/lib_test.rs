use std::path::PathBuf;

use base64::Engine as _;
use serde_json::json;

use super::{class_path, classpath, read_all, request, sidecar_name};
use crate::origin::Origin;

#[test]
fn class_files_are_named_as_in_a_class_folder() {
    let image = Origin::Image {
        image: PathBuf::from("/jdk/lib/modules"),
        entry: String::new(),
    };
    assert_eq!(
        class_path(&image, "/java.base/java/lang/String$1.class"),
        "java/lang/String$1.class"
    );
    let jmod = Origin::Jmod {
        archive: PathBuf::from("/a.jmod"),
        entry: String::new(),
    };
    assert_eq!(class_path(&jmod, "classes/a/B.class"), "a/B.class");
    let jar = Origin::Jar {
        archive: PathBuf::from("/a.jar"),
        entry: String::new(),
    };
    assert_eq!(class_path(&jar, "a/B.class"), "a/B.class");
    let file = Origin::File(PathBuf::from("/out/B.class"));
    assert_eq!(class_path(&file, "/out/B$C.class"), "B$C.class");
}

#[test]
fn the_class_wanted_is_required_and_its_nested_ones_are_not() {
    let names = vec!["a/B.class".to_string(), "a/B$C.class".to_string()];
    let read =
        read_all(&names, |name| Ok((name == "a/B.class").then(|| vec![1, 2]))).expect("read");
    assert_eq!(read, [("a/B.class".to_string(), vec![1, 2])]);
    let missing = read_all(&names, |_| Ok(None)).expect_err("missing");
    assert_eq!(missing.code(), "decompiler.class-missing");
}

#[test]
fn the_sidecar_gets_the_classes_in_base64_and_the_class_wanted() {
    let asked = request(&[
        ("a/B.class".to_string(), vec![0xCA, 0xFE]),
        ("a/B$C.class".to_string(), vec![1]),
    ]);
    let engine = base64::engine::general_purpose::STANDARD;
    assert_eq!(
        asked,
        json!({
            "classes": [
                { "name": "a/B.class", "bytes": engine.encode([0xCA, 0xFE]) },
                { "name": "a/B$C.class", "bytes": engine.encode([1]) },
            ],
            "main": "a/B.class",
        })
    );
}

#[test]
fn the_sidecar_class_path_is_the_packages_jars() {
    let dir = tempfile::tempdir().expect("temp");
    std::fs::create_dir_all(dir.path().join("lib")).expect("lib");
    for name in [
        "vineflower-1.11.2.jar",
        "decompiler-bridge.jar",
        "notes.txt",
    ] {
        std::fs::write(dir.path().join("lib").join(name), "").expect("write");
    }
    assert_eq!(
        classpath(dir.path()),
        ["lib/decompiler-bridge.jar", "lib/vineflower-1.11.2.jar"]
    );
}

#[test]
fn class_files_go_by_the_class_they_hold_or_else_by_where_they_are() {
    // A class file of `org.a.B` (the smallest that parses: no members, no attributes).
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 52, 0, 5];
    bytes.extend([7, 0, 2, 1, 0, 7]);
    bytes.extend(b"org/a/B");
    bytes.extend([7, 0, 4, 1, 0, 16]);
    bytes.extend(b"java/lang/Object");
    bytes.extend([0, 0x21, 0, 1, 0, 3, 0, 0, 0, 0, 0, 0, 0, 0]);
    let file = Origin::File(PathBuf::from("/out/B.class"));
    assert_eq!(sidecar_name(&file, "/out/B.class", &bytes), "org/a/B.class");
    assert_eq!(
        sidecar_name(&file, "/out/B.class", &[1, 2, 3]),
        "B.class",
        "a file that does not read keeps its name"
    );
}
