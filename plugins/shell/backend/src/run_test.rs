use super::*;

fn started(name: &str, text: &str, shell: &str) -> Result<Value> {
    let project = tempfile::tempdir().expect("a folder");
    std::fs::write(project.path().join(name), text).expect("a script");
    let options = Options {
        file: name.into(),
        shell: shell.into(),
        arguments: vec!["a b".into()],
        environment: vec!["X=1=2".into()],
        ..Options::default()
    };
    let find = |name: &str| (name != "fish").then(|| PathBuf::from("/found").join(name));
    let mut launch = launch(project.path(), &options, &find)?;
    // Without the folder, which has another name each time.
    let last = launch["args"].as_array().map_or(0, Vec::len) - 2;
    launch["args"][last] = json!("<script>");
    Ok(launch)
}

#[test]
fn runs_with_the_shell_a_script_names() {
    for (name, text, shell, command, args) in [
        ("a.sh", "echo", "", "/found/bash", vec![]),
        ("a.zsh", "echo", "", "/found/zsh", vec![]),
        (
            "a.sh",
            "#!/no/such/dash -e\n",
            "",
            "/found/dash",
            vec!["-e"],
        ),
        (
            "a.sh",
            "#!/usr/bin/env -S bash -eu\n",
            "",
            "/found/bash",
            vec!["-eu"],
        ),
        ("a.sh", "#!/no/such/dash -e\n", "ksh", "/found/ksh", vec![]),
    ] {
        let launch = started(name, text, shell).expect("a launch");
        let ran = Path::new(launch["command"].as_str().expect("a program"));
        assert_eq!(ran, Path::new(command), "{text}");
        let mut all = args;
        all.extend(["<script>", "a b"]);
        assert_eq!(launch["args"], json!(all));
        assert_eq!(launch["env"], json!({ "X": "1=2" }));
    }
    let missing = started("a.sh", "#!/no/such/fish\n", "").expect_err("no fish");
    assert_eq!(missing.code(), "shell.program-missing");
}

#[test]
fn offers_scripts() {
    let project = Path::new("/p");
    let made = produce(project, Path::new("/p/bin/a.sh")).expect("a configuration");
    assert_eq!(
        made,
        json!({ "name": "a.sh", "options": { "file": "bin/a.sh" } })
    );
    assert!(produce(project, Path::new("/p/.bashrc")).is_none());
    assert_eq!(places(Path::new("/p/a.sh"), "#!/bin/sh\n").len(), 1);
    assert!(places(Path::new("/p/a.sh"), "echo\n").is_empty());
}
