use super::*;
use crate::commits::tests::{hash, repository};

#[test]
fn tags_are_made_pushed_and_deleted() {
    let Some((temp, git)) = repository() else {
        return;
    };
    let root = temp.path();
    let two = hash(&git, root, "HEAD~1");
    create(&git, root, "v1", &two, "").expect("plain");
    create(&git, root, "v2", "HEAD", "").expect_err("not a hash");
    let head = hash(&git, root, "HEAD");
    create(&git, root, "v2", &head, "The second\n\nMore").expect("annotated");
    assert_eq!(hash(&git, root, "v1^{commit}"), two);
    let said = git.text(
        root,
        &["tag", "-l", "--format=%(contents:subject)", "v2"],
        None,
    );
    assert_eq!(said.expect("tag").trim(), "The second");

    let code = |name: &str| create(&git, root, name, &two, "").expect_err(name);
    assert_eq!(code("v1").code(), "git.tag-exists");
    for bad in ["", "-d", "a b", "a..b"] {
        assert_eq!(code(bad).code(), "git.tag-invalid");
    }

    assert_eq!(
        push(&git, root, "v1", &Auth::none())
            .expect_err("alone")
            .code(),
        "git.no-remote"
    );
    let remote = tempfile::tempdir().expect("remote");
    git.run(remote.path(), &["init", "-q", "--bare"], None)
        .expect("init");
    let url = remote.path().display().to_string();
    git.run(root, &["remote", "add", "origin", &url], None)
        .expect("add");
    push(&git, root, "v2", &Auth::none()).expect("push");
    let there = git.text(remote.path(), &["tag"], None).expect("tags");
    assert_eq!(there.trim(), "v2", "that tag alone");

    delete(&git, root, "v1").expect("delete");
    assert_eq!(
        delete(&git, root, "v1").expect_err("gone").code(),
        "git.tag-unknown"
    );
}
