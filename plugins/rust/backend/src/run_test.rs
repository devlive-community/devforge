use super::*;

fn programs() -> Programs<'static> {
    Programs {
        cargo: Path::new("/bin/cargo"),
        own: Path::new("/plugin/devforge-rust"),
        path: Some("/bin"),
    }
}

fn job(launch: &Value) -> Job {
    let text = launch["env"][JOB].as_str().expect("a job");
    serde_json::from_str(text).expect("a job")
}

fn texts(parts: &[&str]) -> Vec<String> {
    parts.iter().map(ToString::to_string).collect()
}

#[test]
fn a_program_is_run_and_debugged_with_the_same_flags() {
    let options = ProgramOptions {
        folder: "app".into(),
        binary: "tool".into(),
        arguments: texts(&["a b"]),
        build_flags: texts(&["--release", " "]),
        environment: texts(&["A=1"]),
        ..ProgramOptions::default()
    };
    let project = Path::new("/work");
    assert_eq!(
        program(project, &options, &programs()).expect("a launch"),
        json!({
            "command": "/bin/cargo", "args": ["run", "--bin", "tool", "--release", "--", "a b"],
            "env": { "PATH": "/bin", "A": "1" }, "cwd": project.join("app"),
        })
    );
    let answer = debug_program(project, &options, &programs(), "/lldb".into()).expect("an answer");
    let job = job(&answer["launch"]);
    assert_eq!(job.flags, ["--bin", "tool", "--release"]);
    assert_eq!((job.args, job.tests), (texts(&["a b"]), false));
    assert_eq!(answer["arguments"]["port"], job.debugger.expect("one").port);
}

#[test]
fn tests_are_chosen_by_name_and_again_by_id() {
    let options = TestOptions {
        package: "shop".into(),
        target: "--test api".into(),
        test: "tests::adds".into(),
        arguments: texts(&["--release", "--", "--nocapture"]),
        ..TestOptions::default()
    };
    let told = |options: &TestOptions, only: &[String]| {
        let job = job(&tests(Path::new("/work"), options, only, &programs()).expect("a launch"));
        (job.flags.join(" "), job.args.join(" "))
    };
    assert_eq!(
        told(&options, &[]),
        (
            "--package shop --test api --release".into(),
            "tests::adds --exact --nocapture".into()
        )
    );
    let module = TestOptions {
        test: "tests::".into(),
        ..TestOptions::default()
    };
    assert_eq!(told(&module, &[]), (String::new(), "tests::".into()));
    let id = |target: &str, name: &str| format!("shop{NUL}{target}{NUL}{name}");
    let plain = TestOptions::default();
    assert_eq!(
        told(&plain, &[id("--lib", "a"), id("--test api", "b")]),
        (
            "--package shop --lib --test api".into(),
            "a b --exact".into()
        )
    );
    assert_eq!(
        told(
            &plain,
            &[id("--lib", "a"), id(DOC, "src/lib.rs - b (line 2)")]
        ),
        (
            "--package shop".into(),
            "a src/lib.rs - b (line 2) --exact".into()
        )
    );
    let only = [id(DOC, "x")];
    let refused = debug_tests(
        Path::new("/work"),
        &plain,
        &only,
        &programs(),
        "/lldb".into(),
    );
    assert_eq!(
        refused.expect_err("refused").code(),
        "rust.debug-documentation"
    );
}

#[test]
fn configurations_are_made_from_files() {
    let dir = tempfile::tempdir().expect("a folder");
    let root = dir.path();
    let write = |path: &str, text: &str| {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(&path, text).expect("written");
        path
    };
    write("Cargo.toml", "[workspace]\nmembers = [\"shop\"]\n");
    write("shop/Cargo.toml", "[package]\nname = \"shop\"\n");
    write("shop/src/lib.rs", "mod order;\n");
    let main = write("shop/src/main.rs", "fn main() {}\n");
    let text = "mod tests {\n#[test]\nfn adds() {}\n}\n";
    let order = write("shop/src/order.rs", text);

    let made = produce_program(root, &main, "fn main() {}").expect("a configuration");
    assert_eq!(
        made,
        json!({ "name": "shop", "options": { "package": "shop", "binary": "shop" } })
    );
    assert_eq!(
        program_places(root, &order, "fn main() {}"),
        Vec::<Value>::new()
    );
    let one = produce_test(root, &order, text, 2).expect("a configuration");
    assert_eq!(
        one,
        json!({ "name": "order::tests::adds",
            "options": { "package": "shop", "target": "--lib", "test": "order::tests::adds" } })
    );
    let module = produce_test(root, &order, text, 0).expect("a configuration");
    assert_eq!(
        (&module["name"], &module["options"]["test"]),
        (&json!("order::tests"), &json!("order::tests::"))
    );
    let all = produce_test(root, &order, text, 9).expect("a configuration");
    assert_eq!(
        (&all["name"], &all["options"]["test"]),
        (&json!("order"), &json!("order::"))
    );
    assert_eq!(produce_test(root, &main, "fn main() {}", 0), None);

    let places = test_places(root, &order, text);
    let lines: Vec<_> = places.iter().map(|place| &place["line"]).collect();
    assert_eq!(lines, [0, 2]);
    let found = locate(&places[1]["location"]).expect("found");
    assert_eq!(Path::new(found["path"].as_str().expect("path")), order);
    assert_eq!(found["line"], 3);
    let doc = json!({ "folder": root.join("shop"), "doc": "src/lib.rs - add (line 2)" });
    assert_eq!(locate(&doc).expect("found")["line"], 2);
    let gone = json!({ "root": main, "test": "gone" });
    assert_eq!(
        locate(&gone).expect_err("gone").code(),
        "rust.test-not-found"
    );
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
    let root = dir.path();
    let text = "#[test]\nfn adds() {}\n";
    for (path, text) in [
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"shop\", \"tool\"]\n",
        ),
        ("shop/Cargo.toml", "[package]\nname = \"shop\"\n"),
        ("tool/Cargo.toml", "[package]\nname = \"tool\"\n"),
        ("shop/src/lib.rs", "mod cart;\n"),
        ("shop/src/cart/mod.rs", text),
        ("shop/src/cart/price.rs", text),
        ("shop/tests/a.rs", text),
        ("shop/tests/b.rs", text),
        ("tool/src/lib.rs", text),
    ] {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("made");
        std::fs::write(&path, text).expect("written");
    }
    let of =
        |path: &str, files: &[&str]| produce_folder(&folder(root, path, files)).expect("tests");
    assert_eq!(
        of(
            "shop/src/cart",
            &["shop/src/cart/mod.rs", "shop/src/cart/price.rs"]
        ),
        json!({ "name": "shop/src/cart",
            "options": { "package": "shop", "target": "--lib", "test": "cart::" } })
    );
    let tests = of("shop/tests", &["shop/tests/a.rs", "shop/tests/b.rs"]);
    assert_eq!(
        tests["options"],
        json!({ "package": "shop", "target": "--test a --test b" })
    );
    let shop = of("shop", &["shop/src/cart/mod.rs", "shop/tests/a.rs"]);
    assert_eq!(shop["options"], json!({ "package": "shop" }));
    assert_eq!(
        produce_folder(&folder(root, "shop", &["shop/src/lib.rs"])),
        None
    );
}
