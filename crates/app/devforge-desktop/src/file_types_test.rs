use super::*;

#[test]
fn a_kind_is_an_ending_or_a_whole_name() {
    for (path, kind) in [
        ("/p/a.A", ".a"),
        ("/p/a.tar.gz", ".gz"),
        ("/p/LICENSE", "license"),
        ("/p/.env", ".env"),
        ("/p/odd.", "odd."),
    ] {
        assert_eq!(kind_of(Path::new(path)).as_deref(), Some(kind), "{path}");
    }
}

#[test]
fn ways_that_mean_nothing_are_passed_over() {
    let value = json!({ ".A": ".JSON", ".b": "text", ".c": "bytes", ".d": "system", ".e": "?" });
    let found: Vec<(String, String)> = treated(&value)
        .into_iter()
        .map(|t| (t.kind, t.ending))
        .collect();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    assert_eq!(found, [pair(".a", ".json"), pair(".b", ".txt")]);
    assert!(treated(&json!("x")).is_empty());
}

#[test]
fn programs_are_told_by_their_ending_or_mode() {
    let temp = tempfile::tempdir().expect("temp");
    let file = temp.path().join("a.a");
    std::fs::write(&file, "x").expect("write");
    assert!(!runs(&file));
    assert!(runs(Path::new("/p/Setup.EXE")));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).expect("mode");
        assert!(runs(&file));
    }
}
