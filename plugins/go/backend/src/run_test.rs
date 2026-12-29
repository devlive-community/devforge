use std::fs;

use super::*;

fn programs() -> Programs<'static> {
    Programs {
        go: Path::new("/go/bin/go"),
        own: Path::new("/p/devforge-go"),
        path: Some("/go/bin:/bin"),
        root: None,
    }
}

fn parsed<T: serde::de::DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("options")
}

#[test]
fn programs_are_run_in_their_module() {
    let project = Path::new("/work");
    let options = parsed(json!({
        "folder": "api", "package": "./cmd/server", "arguments": ["-v", "a b"],
        "buildFlags": ["-race"], "environment": ["MODE=x"],
    }));
    let answer = program(project, &options, &programs()).expect("run");
    assert_eq!(answer["command"], "/go/bin/go");
    assert_eq!(
        answer["args"],
        json!(["run", "-race", "./cmd/server", "-v", "a b"])
    );
    assert_eq!(
        answer["env"],
        json!({ "PATH": "/go/bin:/bin", "MODE": "x" })
    );
    assert_eq!(answer["cwd"], json!(project.join("api")));

    let answer = debug_program(project, &options, &programs(), Path::new("/dlv")).expect("debug");
    let port = answer["arguments"]["port"].as_u64().expect("port");
    assert_eq!(
        answer["launch"]["args"],
        json!(["dap", format!("--listen=127.0.0.1:{port}")])
    );
    assert_eq!(answer["arguments"]["mode"], "debug");
    assert_eq!(
        answer["arguments"]["program"],
        json!(project.join("api").join("cmd/server"))
    );
    assert_eq!(answer["arguments"]["buildFlags"], json!(["-race"]));
    assert_eq!(answer["waitFor"], READY);
}

#[test]
fn tests_are_chosen_by_name() {
    let project = Path::new("/work");
    let go = |options: Value, only: &[&str]| -> Vec<String> {
        let only: Vec<String> = only.iter().map(ToString::to_string).collect();
        let answer = tests(project, &parsed(options), &only, &programs()).expect("run");
        assert_eq!(answer["command"], "/p/devforge-go");
        let args: Vec<String> = parsed(answer["args"].clone());
        assert_eq!(args[0], runner::COMMAND);
        args[7..].to_vec()
    };
    assert_eq!(go(json!({}), &[]), ["-json", "./..."]);
    assert_eq!(
        go(
            json!({ "package": "./shop", "test": "TestA/b (c)", "arguments": ["-race"] }),
            &[]
        ),
        ["-json", "-run=^TestA$/^b_\\(c\\)$", "-race", "./shop"]
    );
    assert_eq!(
        go(json!({ "test": "BenchmarkSum" }), &[]),
        ["-json", "-run=^$", "-bench=^BenchmarkSum$", "./..."]
    );
    assert_eq!(
        go(json!({}), &["a/b\0TestA", "a/b\0TestB/c", "a/d\0"]),
        ["-json", "-run=^TestA$|^TestB$/^c$", "a/b", "a/d"]
    );
}

#[test]
fn tests_of_one_package_are_debugged() {
    let project = Path::new("/work");
    let find = |_: &Path, package: &str| (package == "m/shop").then(|| PathBuf::from("/work/shop"));
    let debug = |options: Value, only: &[String]| {
        debug_tests(
            project,
            &parsed(options),
            only,
            &programs(),
            Path::new("/dlv"),
            &find,
        )
    };
    let answer = debug(json!({}), &["m/shop\0TestA".into()]).expect("debug");
    assert_eq!(answer["arguments"]["program"], "/work/shop");
    assert_eq!(
        answer["arguments"]["args"],
        json!(["-test.v=test2json", "-test.run=^TestA$"])
    );
    let error = debug(json!({}), &[]).expect_err("all");
    assert_eq!(error.code(), "go.debug-one-package");
    let error = debug(json!({ "package": "m/gone" }), &[]).expect_err("gone");
    assert_eq!(error.code(), "go.package-not-found");
}

#[test]
fn files_offer_what_they_run() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    let shop = project.join("api/cmd/shop");
    fs::create_dir_all(&shop).expect("folder");
    let main = "package main\n\nfunc main() {}\n";
    // Alone, a file is run by itself.
    let alone = produce_program(project, &shop.join("main.go"), main).expect("file");
    assert_eq!(
        alone["options"],
        json!({ "folder": "api/cmd/shop", "package": "main.go" })
    );
    fs::write(project.join("api/go.mod"), "module m\n").expect("write");
    let made = produce_program(project, &shop.join("main.go"), main).expect("package");
    assert_eq!(
        made,
        json!({ "name": "shop", "options": { "folder": "api", "package": "./cmd/shop" } })
    );
    assert_eq!(
        program_places(&shop.join("main.go"), main),
        [json!({ "line": 2, "name": "shop" })]
    );
    assert_eq!(
        produce_program(project, &shop.join("a.go"), "package shop\nfunc main() {}"),
        None
    );

    let tests = "package main\n\nfunc TestA(t *testing.T) {}\n";
    let path = shop.join("a_test.go");
    fs::write(&path, tests).expect("write");
    let made = produce_test(project, &path, tests, 2).expect("test");
    assert_eq!(made["name"], "TestA");
    assert_eq!(made["options"]["test"], "TestA");
    let whole = produce_test(project, &path, tests, 0).expect("package");
    assert_eq!(whole["options"].get("test"), None);
    let places = test_places(&path, tests);
    assert_eq!(places.len(), 1);
    assert_eq!(
        locate(&places[0]["location"]).expect("place"),
        json!({ "path": path, "line": 3 })
    );
    assert!(test_places(&shop.join("a.go"), tests).is_empty());
}

fn folder(project: &Path, path: &str, files: &[&str]) -> TestFolder {
    TestFolder {
        project: project.to_path_buf(),
        path: project.join(path),
        files: files.iter().map(|file| project.join(file)).collect(),
    }
}

#[test]
fn a_folder_of_tests_is_run() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    fs::create_dir_all(project.join("api/cart")).expect("folder");
    fs::write(project.join("api/go.mod"), "module m\n").expect("write");
    let of = |path: &str| produce_folder(&folder(project, path, &["api/cart/a_test.go"]));
    assert_eq!(
        of("api/cart"),
        Some(
            json!({ "name": "api/cart", "options": { "folder": "api", "package": "./cart/..." } })
        )
    );
    assert_eq!(of("api").expect("tests")["options"]["package"], "./...");
    assert_eq!(produce_folder(&folder(project, "api", &["api/a.go"])), None);
}
