use std::path::Path;

use super::{answer, dump, jcmd};

#[test]
fn a_deadlock_is_told_apart() {
    let output = "42:\n2026-12-24 10:00:00\nFull thread dump\n\n\"main\" #1\n\n\
                  Found one Java-level deadlock:\n=====\n\"a\":\n  waits for \"b\"\n\nFound 1 deadlock.\n\n";
    let told = answer(output, 42);
    assert_eq!(
        told["text"],
        "2026-12-24 10:00:00\nFull thread dump\n\n\"main\" #1"
    );
    let deadlock = told["deadlock"].as_str().expect("a deadlock");
    assert!(deadlock.starts_with("Found one") && deadlock.ends_with("Found 1 deadlock."));
    let told = answer("42:\r\n\"main\" #1\r\n", 42);
    assert_eq!(told["text"], "\"main\" #1");
    assert!(told["deadlock"].is_null());
}

#[test]
fn a_runtime_without_the_tool_borrows_it() {
    let dir = tempfile::tempdir().expect("temp");
    let (jre, jdk) = (dir.path().join("jre"), dir.path().join("jdk"));
    for bin in [&jre, &jdk] {
        std::fs::create_dir(bin).expect("dir");
    }
    let tool = jdk.join(if cfg!(windows) { "jcmd.exe" } else { "jcmd" });
    std::fs::write(&tool, "").expect("write");
    let java = jre.join("java");
    assert_eq!(jcmd(&java, || Some(jdk.join("java"))).expect("found"), tool);
    let missing = jcmd(&java, || None).expect_err("none");
    assert_eq!(missing.code(), "run.threads.no-jdk");
    let refused = dump(Path::new("/nowhere/jcmd"), 1).expect_err("not there");
    assert_eq!(refused.code(), "run.threads.failed");
}
