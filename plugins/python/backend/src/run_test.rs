use super::*;

fn python(name: &str) -> Option<PathBuf> {
    (name == "python3").then(|| PathBuf::from("/bin/python3"))
}

fn options(value: Value) -> ScriptOptions {
    serde_json::from_value(value).expect("options")
}

#[test]
fn files_and_modules_are_run_in_the_project() {
    let project = Path::new("/work");
    let file = options(json!({
        "file": "app/main.py", "arguments": ["a b"], "interpreterOptions": ["-O"],
        "environment": ["MODE=x=y", " "],
    }));
    let answer = script(project, &file, "", &python).expect("file").launch();
    assert_eq!(answer["command"], "/bin/python3");
    assert_eq!(
        answer["args"],
        json!(["-O", project.join("app/main.py"), "a b"])
    );
    assert_eq!(answer["env"]["MODE"], "x=y");
    assert_eq!(answer["env"]["PYTHONUNBUFFERED"], "1");
    let path = answer["env"]["PYTHONPATH"].as_str().expect("path");
    assert!(path.starts_with("/work"));

    let module = options(json!({ "module": "http.server", "workingDirectory": "web" }));
    let answer = script(project, &module, "", &python)
        .expect("module")
        .launch();
    assert_eq!(answer["args"], json!(["-m", "http.server"]));
    assert_eq!(answer["cwd"], json!(project.join("web")));

    for wrong in [json!({}), json!({ "file": "a.py", "module": "a" })] {
        let error = script(project, &options(wrong), "", &python).expect_err("which");
        assert_eq!(error.code(), "python.file-or-module");
    }
    let wrong = options(json!({ "file": "a.py", "environment": ["MODE"] }));
    let error = script(project, &wrong, "", &python).expect_err("variable");
    assert_eq!(error.code(), "python.environment-invalid");
}

#[test]
fn a_debugged_program_waits_for_the_debugger() {
    let project = Path::new("/work");
    let file = options(json!({ "file": "a.py", "arguments": ["x"] }));
    let has = Installed {
        version: (3, 12),
        pytest: false,
        debugpy: None,
    };
    let program = script(project, &file, "", &python).expect("file");
    let answer = program
        .debug(
            &has,
            Path::new("/d/debugpy"),
            Some(Path::new("/d/runner.py")),
        )
        .expect("answer");
    let port = answer["arguments"]["port"].as_u64().expect("port");
    assert_eq!(
        answer["launch"]["args"],
        json!([
            "-Xfrozen_modules=off",
            "/d/debugpy",
            "--listen",
            format!("127.0.0.1:{port}"),
            "--wait-for-client",
            project.join("a.py"),
            "x"
        ])
    );
    assert_eq!(answer["arguments"]["rules"][0]["path"], "/d/runner.py");
}

#[test]
fn python_files_offer_to_run() {
    let project = Path::new("/work");
    let text = "\nif __name__ == \"__main__\":\n    pass\n";
    assert_eq!(
        places(&project.join("app/a.py"), text),
        [json!({ "line": 1, "name": "a.py" })]
    );
    assert!(places(&project.join("a.txt"), text).is_empty());
    assert_eq!(
        produce(project, &project.join("app/a.py")),
        Some(json!({ "name": "a.py", "options": { "file": "app/a.py" } }))
    );
    assert_eq!(produce(project, &project.join("a.pyi")), None);
}
