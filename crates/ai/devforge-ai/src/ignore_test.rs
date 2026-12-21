use super::Ignore;

#[test]
fn defaults_keep_secrets_home() {
    let ignore = Ignore::default();
    for path in [
        ".env",
        "app/.env.local",
        "certs/server.pem",
        "deploy/key.key",
        "home/id_rsa.pub",
        "secrets/db.txt",
        "a/secrets/b/c",
    ] {
        assert!(ignore.ignores(path), "{path}");
    }
    for path in [
        "src/main.rs",
        "environment.md",
        "secrets.md",
        "keys/readme.md",
    ] {
        assert!(!ignore.ignores(path), "{path}");
    }
}

#[test]
fn rules_follow_gitignore() {
    let mut ignore = Ignore::new([]);
    ignore.add("# comment\n/build\nlogs/\n*.log\n!keep.log\ndocs/**/draft-*\n\n");
    assert!(ignore.ignores("build/out.jar"));
    assert!(!ignore.ignores("src/build/x"), "anchored at the root");
    assert!(ignore.ignores("a/logs/today"));
    assert!(
        !ignore.ignores("logs"),
        "a directory rule needs something inside"
    );
    assert!(ignore.ignores("x/err.log"));
    assert!(!ignore.ignores("x/keep.log"), "taken back");
    assert!(ignore.ignores("docs/a/b/draft-1.md"));
    assert!(ignore.ignores("docs/draft-2.md"));
    assert!(!ignore.ignores("other/docs/draft-3.md"));
    assert!(!ignore.ignores(""));
}
