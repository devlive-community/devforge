use super::{TOOLS, maven_repository, tool};

#[test]
fn every_library_is_named_and_pinned() {
    for tool in TOOLS {
        assert!(
            tool.libraries
                .iter()
                .any(|l| l.artifact.starts_with(tool.id))
        );
        for library in tool.libraries {
            assert_eq!(library.sha256.len(), 64, "{}", library.artifact);
            assert!(library.size > 0);
        }
    }
    let data = tool("pmd")
        .and_then(|pmd| pmd.libraries.iter().find(|l| !l.classifier.is_empty()))
        .expect("a classified jar");
    assert_eq!(
        data.url(),
        "https://repo.maven.apache.org/maven2/org/xmlresolver/xmlresolver/5.3.3/xmlresolver-5.3.3-data.jar"
    );
}

#[test]
fn a_jar_is_taken_from_the_machine_when_it_is_whole() {
    let dir = tempfile::tempdir().expect("temp");
    let library = tool("checkstyle").expect("tool").libraries[0];
    let (data, maven) = (dir.path().join("data"), dir.path().join("maven"));
    let find = || library.local(Some(&data), Some(&maven));
    assert_eq!(find(), None);
    let there = maven.join(library.repository_path());
    std::fs::create_dir_all(there.parent().expect("parent")).expect("folder");
    std::fs::write(&there, "cut short").expect("write");
    assert_eq!(find(), None);
    let whole = vec![0; usize::try_from(library.size).expect("size")];
    std::fs::write(&there, whole).expect("write");
    assert_eq!(find(), Some(there));
}

#[test]
fn the_maven_repository_may_be_moved() {
    let home = tempfile::tempdir().expect("temp");
    assert_eq!(
        maven_repository(home.path()),
        home.path().join(".m2/repository")
    );
    std::fs::create_dir_all(home.path().join(".m2")).expect("folder");
    std::fs::write(
        home.path().join(".m2/settings.xml"),
        "<settings><localRepository>${user.home}/jars</localRepository></settings>",
    )
    .expect("write");
    assert_eq!(maven_repository(home.path()), home.path().join("jars"));
}
