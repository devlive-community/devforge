use super::*;

fn found() -> Result<PathBuf> {
    Ok("/bin/cmake".into())
}

fn told(answer: Result<Value>) -> Job {
    let answer = answer.expect("an answer");
    let launch = answer.get("launch").unwrap_or(&answer);
    let text = launch["env"][JOB].as_str().expect("a job");
    let job: Job = serde_json::from_str(text).expect("a job");
    if let Some(debugger) = &job.debugger {
        assert_eq!(answer["arguments"]["port"], debugger.port);
    }
    job
}

#[test]
fn a_target_goes_before_a_file() {
    let project = Path::new("/work");
    let mut options: ProgramOptions = serde_json::from_value(json!({
        "target": "app", "file": "a.cpp", "folder": "shop", "configure": ["-GNinja", " "],
        "arguments": ["x"],
    }))
    .expect("options");
    let programs = Programs {
        cmake: &found,
        own: Path::new("/plugin/devforge-cpp"),
        lldb: Some(Path::new("/lldb")),
        compilers: None,
    };
    let job = told(program(project, &options, &programs));
    let What::Target { cmake, target, run } = job.what else {
        panic!("a target");
    };
    assert_eq!(
        (&*target, run.args, run.cwd),
        ("app", vec!["x".into()], "/work".into())
    );
    assert_eq!(cmake.build, project.join("shop").join("build"));
    assert_eq!(
        (&*cmake.kind, cmake.options),
        ("Debug", vec!["-GNinja".to_string()])
    );
    options.target = String::new();
    let missing = || Err(Error::new("cpp.cmake-missing"));
    let programs = Programs {
        cmake: &missing,
        lldb: None,
        compilers: None,
        ..programs
    };
    let job = told(program(project, &options, &programs));
    assert!(matches!(job.what, What::File { file, .. } if file == project.join("a.cpp")));
    assert!(job.debugger.is_none());
    options.file = String::new();
    let none = program(project, &options, &programs).expect_err("nothing to run");
    assert_eq!(none.code(), "cpp.no-target");
}

#[test]
fn one_test_is_debugged() {
    let programs = Programs {
        cmake: &found,
        own: Path::new("/plugin/devforge-cpp"),
        lldb: Some(Path::new("/lldb")),
        compilers: None,
    };
    let run = |only: &[String]| tests(Path::new("/work"), &TestOptions::default(), only, &programs);
    assert_eq!(run(&[]).expect_err("all").code(), "cpp.debug-one-test");
    let job = told(run(&["Cart.Adds".into()]));
    assert!(matches!(job.what, What::Tests { names, .. } if names == ["Cart.Adds"]));
}

#[test]
fn configurations_are_made_from_files() {
    let dir = tempfile::tempdir().expect("a folder");
    let project = dir.path();
    let write = |path: &str, text: &str| {
        // With the separators of the system, as paths are told.
        let path: PathBuf = project.join(path).components().collect();
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(&path, text).expect("written");
        path
    };
    write(
        "app/CMakeLists.txt",
        "project(app)\nadd_executable(tool main.cpp)\n",
    );
    let text = "int main() {}\nTEST(Cart, Adds) {}\n";
    let main = write("app/main.cpp", text);
    let alone = write("alone.c", text);
    assert_eq!(
        produce_program(project, &main, text),
        Some(
            json!({ "name": "tool", "options": { "folder": "app", "target": "tool",
            "buildFolder": "build", "buildType": "Debug" } })
        )
    );
    assert_eq!(
        produce_program(project, &alone, text),
        Some(json!({ "name": "alone", "options": { "file": "alone.c" } }))
    );
    assert_eq!(
        program_places(&project.join("a.h"), text),
        Vec::<Value>::new()
    );
    assert_eq!(
        produce_test(project, &main, text, 1),
        Some(
            json!({ "name": "Cart.Adds", "options": { "folder": "app", "test": "Cart.Adds",
            "buildFolder": "build", "buildType": "Debug" } })
        )
    );
    assert_eq!(produce_test(project, &alone, text, 1), None);
    let places = test_places(project, &main, text);
    assert_eq!(
        locate(&places[0]["location"]).expect("found"),
        json!({ "path": main, "line": 2 })
    );
    let gone = locate(&location(project, "gone")).expect_err("gone");
    assert_eq!(gone.code(), "cpp.test-not-found");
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
    let dir = tempfile::tempdir().expect("a folder");
    let project = dir.path();
    for (path, text) in [
        (
            "app/CMakeLists.txt",
            "project(app)\nadd_executable(tool main.cpp)\n",
        ),
        ("app/tests/cart.cpp", "TEST(Cart, Adds) {}\n"),
    ] {
        let path = project.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(&path, text).expect("written");
    }
    let of = |path: &str| {
        produce_folder(&folder(project, path, &["app/tests/cart.cpp"])).expect("tests")
    };
    assert_eq!(of("app")["options"]["arguments"], Value::Null);
    let tests = of("app/tests");
    assert_eq!(tests["options"]["folder"], "app");
    assert_eq!(
        tests["options"]["arguments"],
        json!(["-R", "^(Cart\\.Adds)($|/)"])
    );
}
