use super::*;

#[test]
fn versions_are_written_the_way_toolchains_are_compared() {
    for (said, wanted) in [
        ("go1.27.2", "1.27.2"),
        ("go1.23rc2", "1.23-rc2"),
        ("v22.1.0", "22.1.0"),
        ("3.15.0a1", "3.15.0-a1"),
        ("3.12.3+", "3.12.3"),
        ("rustc 1.94.0-nightly (abc 2026-01-01)", "1.94.0-nightly"),
        ("15", "15"),
    ] {
        assert_eq!(version(said).as_deref(), Some(wanted), "{said}");
    }
    assert_eq!(version("none"), None);
}

#[test]
fn what_is_found_twice_is_answered_once() {
    let folder = tempfile::tempdir().expect("folder");
    let home = folder.path().to_path_buf();
    let candidates = [
        ("PATH", home.join("a")),
        ("pyenv", home.join("b")),
        ("PATH", home.join("broken")),
    ];
    let answer = answer("python", &candidates, &|program| {
        (!program.ends_with("broken")).then(|| Sdk {
            vendor: None,
            version: "3.12.1".into(),
            arch: "arm64".into(),
            home: home.clone(),
            programs: vec![("python", program.to_path_buf())],
        })
    });
    let all = answer["toolchains"].as_array().expect("list");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0]["source"]["how"], "PATH");
    assert_eq!(all[0]["arch"], "aarch64");
    assert_eq!(all[0]["executables"]["python"], json!(home.join("a")));
}

#[test]
fn a_program_of_the_project_must_be_there() {
    let folder = tempfile::tempdir().expect("folder");
    let go = folder.path().join("go");
    let bound = json!({ "executables": { "go": go } });
    assert_eq!(program(&bound, "go"), None);
    std::fs::write(&go, "").expect("write");
    assert_eq!(program(&bound, "go"), Some(go));
    assert_eq!(program(&Value::Null, "go"), None);
}

#[test]
fn versions_kept_beside_each_other_are_found_the_last_first() {
    let folder = tempfile::tempdir().expect("folder");
    for name in ["v18/bin", "v20/bin", "alias"] {
        std::fs::create_dir_all(folder.path().join(name)).expect("folder");
    }
    let found = beside("nvm", folder.path(), "bin");
    let folders: Vec<PathBuf> = found.into_iter().map(|place| place.folder).collect();
    assert_eq!(
        folders,
        [folder.path().join("v20/bin"), folder.path().join("v18/bin")]
    );
}

#[cfg(unix)]
#[test]
fn a_program_may_write_much_but_not_without_end() {
    let run = |script: &str| super::output(std::process::Command::new("sh").args(["-c", script]));
    let (status, text) = run("head -c 300000 /dev/zero | tr '\\0' a").expect("it ends");
    assert!(status.success());
    assert_eq!(text.len(), 300_000);
    assert!(run("exec yes").is_none());
}
