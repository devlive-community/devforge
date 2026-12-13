use std::io::Write;
use std::path::Path;

use devforge_index::SharedIndex;

use super::{JdkClasses, jdk_bundle, jdk_key};
use crate::keys::{CLASSES, MEMBERS, QUALIFIED};

/// A JDK 8 layout whose `rt.jar` holds the fixture classes.
fn jdk8(home: &Path, release: &str) {
    let classes = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/classes");
    std::fs::create_dir_all(home.join("jre/lib")).expect("dirs");
    std::fs::write(home.join("release"), release).expect("release");
    let file = std::fs::File::create(home.join("jre/lib/rt.jar")).expect("jar");
    let mut jar = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for entry in std::fs::read_dir(classes.join("demo")).expect("classes") {
        let path = entry.expect("entry").path();
        let name = format!("demo/{}", path.file_name().expect("name").to_string_lossy());
        jar.start_file(name, options).expect("start");
        jar.write_all(&std::fs::read(&path).expect("read"))
            .expect("write");
    }
    jar.finish().expect("finish");
}

fn versions() -> Vec<(String, u32)> {
    crate::keys::INDEXES
        .iter()
        .map(|id| (id.to_string(), 3))
        .collect()
}

#[test]
fn a_jdk_bundle_holds_the_keys_of_its_classes() {
    let home = tempfile::tempdir().expect("temp");
    jdk8(
        home.path(),
        "JAVA_VERSION=\"1.8.0_202\"\nIMPLEMENTOR=\"Demo\"\n",
    );
    assert!(matches!(
        JdkClasses::of(home.path()),
        Ok(JdkClasses::Jar(_))
    ));
    let key = jdk_key(home.path()).expect("key");
    assert!(key.starts_with("jdk-1.8.0_202-"), "{key}");
    assert!(devforge_index::valid_shared_key(&key), "{key}");
    assert_eq!(
        jdk_key(home.path()).expect("key"),
        key,
        "the same JDK, the same key"
    );

    let mut shares = Vec::new();
    let built = jdk_bundle(home.path(), &key, &versions(), &mut |share| {
        shares.push(share);
        Ok(())
    })
    .expect("builds");
    assert!(!shares.is_empty() && shares.iter().all(|s| (0.0..1.0).contains(s)));
    let bundle = SharedIndex::decode(&built.encode("test")).expect("reads");
    let holders = bundle.get(QUALIFIED, 3, b"demo.Outer");
    assert_eq!(holders.len(), 1, "nested classes add no file of their own");
    let path = bundle.path(holders[0].0).expect("path");
    assert_eq!(
        path, "jar:jre/lib/rt.jar!/demo/Outer.class",
        "relative to the JDK"
    );
    assert_eq!(
        bundle.get(CLASSES, 3, b"Inner").len(),
        1,
        "member classes are keys"
    );
    assert_eq!(bundle.get(MEMBERS, 3, b"compareTo").len(), 1);
    assert_eq!(
        bundle.get(MEMBERS, 3, b"area").len(),
        1,
        "members of member classes too"
    );
    assert!(
        bundle.get(MEMBERS, 3, b"Outer").is_empty(),
        "constructors are not members"
    );
}

#[test]
fn another_jdk_has_another_key_and_a_folder_without_classes_is_refused() {
    let first = tempfile::tempdir().expect("temp");
    let second = tempfile::tempdir().expect("temp");
    jdk8(first.path(), "JAVA_VERSION=\"1.8.0_202\"\n");
    jdk8(
        second.path(),
        "JAVA_VERSION=\"1.8.0_202\"\nIMPLEMENTOR=\"Other\"\n",
    );
    assert_ne!(
        jdk_key(first.path()).expect("key"),
        jdk_key(second.path()).expect("key")
    );

    let empty = tempfile::tempdir().expect("temp");
    assert_eq!(
        jdk_key(empty.path()).expect_err("no classes").code(),
        "java.jdk.invalid"
    );

    let stopped = jdk_bundle(first.path(), "k", &versions(), &mut |_| {
        Err(devforge_base::Error::new("task.cancelled"))
    })
    .expect_err("stopped");
    assert_eq!(stopped.code(), "task.cancelled");
}
