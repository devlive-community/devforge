use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::{Value, json};

use super::{class_files, made_by_server, recompile, remember, texts};

/// A class file with `entries` as the texts of its constant pool, between entries of other
/// kinds.
fn class(entries: &[&str]) -> Vec<u8> {
    let mut bytes = vec![0xCA, 0xFE, 0xBA, 0xBE, 0, 0, 0, 65];
    let count = u16::try_from(entries.len() + 4).expect("few");
    bytes.extend(count.to_be_bytes());
    // A long takes two places; then a reference to a class.
    bytes.extend([5, 0, 0, 0, 0, 0, 0, 0, 7]);
    bytes.extend([7, 0, 4]);
    for entry in entries {
        bytes.push(1);
        bytes.extend(u16::try_from(entry.len()).expect("short").to_be_bytes());
        bytes.extend(entry.as_bytes());
    }
    bytes
}

#[test]
fn the_compiler_shows_in_the_names_it_gives() {
    let made = |entries: &[&str]| made_by_server(&texts(&class(entries)).expect("a class"));
    assert!(made(&["Code", "lambda$0"]));
    assert!(made(&["$SWITCH_TABLE$demo$Color"]));
    assert!(!made(&["lambda$main$0"]));
    assert!(!made(&["lambda$", "Code"]));
    assert_eq!(texts(b"PK\x03\x04 not a class"), None);
    assert_eq!(texts(&class(&["cut off"])[..20]), None);
}

fn url(path: &Path) -> String {
    let path = path.display().to_string().replace('\\', "/");
    if path.starts_with('/') {
        format!("file://{path}")
    } else {
        format!("file:///{path}")
    }
}

/// A project with one module, its sources in `src` and its classes in `out`.
fn project(root: &Path) -> Value {
    fs::create_dir_all(root.join("src/demo")).expect("src");
    fs::create_dir_all(root.join("out/demo")).expect("out");
    json!({ "modules": { "app": {
        "kind": "java",
        "contentRoots": [{ "sourceRoots": [{ "path": url(&root.join("src")), "kind": "main" }] }],
        "dependencies": [],
        "properties": { "java": { "output": url(&root.join("out")), "languageLevel": "17" } },
    } } })
}

#[test]
fn without_a_compiler_the_classes_stay() {
    let dir = tempfile::tempdir().expect("temp");
    let model = project(dir.path());
    let file = dir.path().join("out/demo/A.class");
    fs::write(dir.path().join("src/demo/A.java"), "x").expect("source");
    fs::write(&file, class(&["A.java"])).expect("class");
    let mut remembered = remember(&model);
    let changed = class(&["A.java", "lambda$0"]);
    fs::write(&file, &changed).expect("changed");
    let none = recompile(&model, &mut remembered, |_| None).expect("nothing to do it with");
    assert_eq!(none, 0);
    assert_eq!(fs::read(&file).expect("kept"), changed);
    assert!(remember(&json!(null)).files.is_empty());
}

fn javac() -> Option<PathBuf> {
    let home = std::env::var_os("JAVA_HOME").map(PathBuf::from)?;
    let javac = home.join(format!("bin/javac{}", std::env::consts::EXE_SUFFIX));
    javac.is_file().then_some(javac)
}

#[test]
fn what_javac_made_is_made_by_it_again() {
    // Where there is no JDK there is nothing to try.
    let Some(javac) = javac() else { return };
    let dir = tempfile::tempdir().expect("temp");
    let model = project(dir.path());
    let source = dir.path().join("src/demo/A.java");
    let out = dir.path().join("out");
    let write = |text: &str| {
        fs::write(
            &source,
            format!("package demo; class A {{ Runnable r() {{ return () -> System.out.println(\"{text}\"); }} }} class B {{}}"),
        )
        .expect("source");
    };
    write("one");
    let compiled = Command::new(&javac)
        .arg("-d")
        .arg(&out)
        .arg(&source)
        .status()
        .expect("javac");
    assert!(compiled.success());
    // One the language server had compiled before the program started.
    let own = out.join("demo/Own.class");
    fs::write(&own, class(&["A.java", "lambda$0"])).expect("own");
    let mut remembered = remember(&model);
    assert_eq!(remembered.files.len(), 3);
    let compiler = |level: Option<&str>| {
        assert_eq!(level, Some("17"));
        Some((javac.clone(), 17))
    };
    assert_eq!(
        recompile(&model, &mut remembered, compiler).expect("same"),
        0
    );

    write("two!");
    let theirs = class(&["A.java", "lambda$0", "more"]);
    fs::write(out.join("demo/A.class"), &theirs).expect("theirs");
    fs::write(&own, &theirs).expect("own changed");
    assert_eq!(
        recompile(&model, &mut remembered, compiler).expect("again"),
        1
    );
    let bytes = fs::read(out.join("demo/A.class")).expect("made");
    let names = texts(&bytes).expect("a class");
    assert!(names.contains(&"two!") && names.contains(&"lambda$r$0"));
    assert_eq!(fs::read(&own).expect("own"), theirs);
    // Nothing else came along, and the same change is not made twice.
    assert_eq!(class_files(&out).len(), 3);
    assert_eq!(
        recompile(&model, &mut remembered, compiler).expect("done"),
        0
    );

    // Code javac refuses leaves the language server's class.
    fs::write(&source, "package demo; class A { nonsense }").expect("broken");
    let broken = class(&["A.java", "lambda$0", "broken"]);
    fs::write(out.join("demo/A.class"), &broken).expect("theirs");
    assert_eq!(
        recompile(&model, &mut remembered, compiler).expect("kept"),
        0
    );
    assert_eq!(fs::read(out.join("demo/A.class")).expect("kept"), broken);
}
