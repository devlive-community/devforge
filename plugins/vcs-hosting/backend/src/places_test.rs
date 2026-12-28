use super::*;

const FILES: &[&str] = &[
    "Cargo.toml",
    "README.md",
    "crates/core/src/lib.rs",
    "crates/app/src/lib.rs",
    "frontend/src/App.tsx",
    "java/src/main/java/org/x/Foo.java",
    "tools/run.py",
];

fn found(text: &str) -> Vec<(String, String, Option<u32>)> {
    let units: Vec<u16> = text.encode_utf16().collect();
    Files::new("team/app", FILES.iter().copied())
        .places(text)
        .into_iter()
        .map(|place| {
            let shown = String::from_utf16_lossy(&units[place.from..place.to]);
            (shown, place.path, place.line)
        })
        .collect()
}

fn one(shown: &str, path: &str, line: Option<u32>) -> Vec<(String, String, Option<u32>)> {
    vec![(shown.into(), path.into(), line)]
}

#[test]
fn files_are_found_the_way_tools_write_them() {
    let rust = "  --> crates/core/src/lib.rs:12:5";
    assert_eq!(
        found(rust),
        one("crates/core/src/lib.rs:12:5", FILES[2], Some(12))
    );
    // Run in a folder of the project, and written by tsc.
    assert_eq!(
        found("错误 src/App.tsx(3,9): error TS2322"),
        one("src/App.tsx", FILES[4], Some(3))
    );
    assert_eq!(
        found("\tat org.x.Foo.bar(Foo.java:42)"),
        one("Foo.java:42", FILES[5], Some(42))
    );
    assert_eq!(
        found("  File \"/builds/team/app/tools/run.py\", line 7, in <module>"),
        one("/builds/team/app/tools/run.py", FILES[6], Some(7))
    );
    assert_eq!(
        found(r"D:\a\app\app\frontend\src\App.tsx:8: oops"),
        one(r"D:\a\app\app\frontend\src\App.tsx:8", FILES[4], Some(8))
    );
    assert_eq!(
        found("see /home/runner/work/app/app/Cargo.toml."),
        one("/home/runner/work/app/app/Cargo.toml", FILES[0], None)
    );
}

#[test]
fn what_could_be_another_file_is_left_alone() {
    for text in [
        "src/lib.rs:3",
        "/usr/share/doc/README.md:1",
        "at 12:30:45 all is well",
        "https://example.com/a/b:80/c",
        "reading README.md",
        "",
    ] {
        assert_eq!(found(text), [], "{text}");
    }
}
