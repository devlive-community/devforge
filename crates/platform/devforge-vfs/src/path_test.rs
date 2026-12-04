use std::path::Path;

use super::VfsPath;

fn p(text: &str) -> VfsPath {
    VfsPath::parse(text).expect(text)
}

#[test]
fn parses_and_normalizes() {
    let path = p("file:///home//me/./demo/../src/Main.java");
    assert_eq!(path.to_string(), "file:///home/me/src/Main.java");
    assert_eq!(path.scheme().as_str(), "file");
    assert_eq!(path.file_name(), Some("Main.java"));
    assert_eq!(path.extension(), Some("java"));
    assert_eq!(p("file:///a/b/").path(), "/a/b");
}

#[test]
fn rejects_malformed_paths() {
    for text in [
        "no-scheme",
        "File:///x",
        "file://relative/x",
        "file:///../escape",
        "file:///a\0b",
    ] {
        assert!(VfsPath::parse(text).is_err(), "{text}");
    }
}

#[test]
fn handles_archive_entries() {
    let entry = p("jar:///libs/spring.jar!/org/x/../A.class");
    assert_eq!(entry.path(), "/libs/spring.jar!/org/A.class");
    assert_eq!(
        entry.archive_split(),
        Some(("/libs/spring.jar", "/org/A.class"))
    );
    let parent = entry.parent().expect("parent");
    assert_eq!(parent.path(), "/libs/spring.jar!/org");
    let root = parent.parent().expect("archive root");
    assert_eq!(root.path(), "/libs/spring.jar!/");
    assert_eq!(root.parent(), None);

    let nested = p("jar:///a.zip!/lib/b.jar!/C.class");
    assert_eq!(
        nested.archive_split(),
        Some(("/a.zip!/lib/b.jar", "/C.class"))
    );
}

#[test]
fn navigates_parents_and_joins() {
    let file = p("file:///a/b/c.txt");
    assert_eq!(file.parent().expect("parent").path(), "/a/b");
    assert_eq!(p("file:///a").parent().expect("parent").path(), "/");
    assert_eq!(p("file:///").parent(), None);
    assert_eq!(
        p("file:///a/b").join("../c/d.txt").expect("join").path(),
        "/a/c/d.txt"
    );
    assert!(p("file:///a").join("../../x").is_err());
}

#[test]
fn checks_ancestry_on_segment_boundaries() {
    let dir = p("file:///a/b");
    assert!(p("file:///a/b/c").starts_with(&dir));
    assert!(p("file:///a/b").starts_with(&dir));
    assert!(!p("file:///a/bc").starts_with(&dir));
    assert!(!p("jar:///a/b/c").starts_with(&dir));
    assert!(p("file:///x").starts_with(&p("file:///")));
}

#[test]
fn extension_ignores_dotfiles() {
    assert_eq!(p("file:///repo/.gitignore").extension(), None);
    assert_eq!(p("file:///repo/archive.tar.gz").extension(), Some("gz"));
}

#[test]
fn converts_local_paths() {
    let local = if cfg!(windows) {
        Path::new(r"C:\work\demo\Main.java")
    } else {
        Path::new("/work/demo/Main.java")
    };
    let path = VfsPath::from_local(local).expect("absolute");
    assert_eq!(path.to_local().as_deref(), Some(local));
    assert!(VfsPath::from_local(Path::new("relative/x")).is_err());
    assert_eq!(p("jar:///a.jar!/A.class").to_local(), None);
}

#[test]
fn serializes_as_text() {
    let path = p("jrt:///java.base/java/lang/String.class");
    let json = serde_json::to_string(&path).expect("serialize");
    assert_eq!(json, r#""jrt:///java.base/java/lang/String.class""#);
    assert_eq!(
        serde_json::from_str::<VfsPath>(&json).expect("deserialize"),
        path
    );
}

#[cfg(windows)]
#[test]
fn verbatim_and_plain_drive_paths_are_the_same() {
    let plain = VfsPath::from_local(Path::new(r"C:\work\shop")).expect("plain");
    let verbatim = VfsPath::from_local(Path::new(r"\\?\C:\work\shop")).expect("verbatim");
    assert_eq!(plain, verbatim);
    assert_eq!(plain.to_string(), "file:///C:/work/shop");
    assert_eq!(
        verbatim.to_local().expect("local"),
        Path::new(r"C:/work/shop")
    );
}
