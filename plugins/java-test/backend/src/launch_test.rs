use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Options, RUNNER, answer, debug_answer, java, runner_args};

fn options(scope: &str) -> Options {
    Options {
        scope: scope.into(),
        class_name: "a.OrderTest".into(),
        method_name: "totals".into(),
        package_name: "a".into(),
        ..Options::default()
    }
}

#[test]
fn the_runner_is_told_what_to_run() {
    let root = Path::new("/p/test-classes");
    let args =
        |scope: &str| runner_args(&options(scope), &[], &[root.to_path_buf()]).expect("args");
    assert_eq!(args("class"), ["--class", "a.OrderTest"]);
    assert_eq!(args(""), ["--class", "a.OrderTest"]);
    assert_eq!(args("method"), ["--method", "a.OrderTest#totals"]);
    assert_eq!(
        args("package"),
        ["--package", "a", "--root", "/p/test-classes"]
    );
    assert_eq!(args("module"), ["--root", "/p/test-classes"]);
    let again = runner_args(
        &options("class"),
        &["[engine:x]/[method:a()]".into()],
        &[root.to_path_buf()],
    )
    .expect("ids");
    assert_eq!(again, ["--id", "[engine:x]/[method:a()]"]);
    let empty = Options::default();
    assert_eq!(
        runner_args(&empty, &[], &[root.to_path_buf()])
            .expect_err("class")
            .code(),
        "java-test.no-class"
    );
    let no_method = Options {
        scope: "method".into(),
        class_name: "a.B".into(),
        ..Options::default()
    };
    assert_eq!(
        runner_args(&no_method, &[], &[root.to_path_buf()])
            .expect_err("method")
            .code(),
        "java-test.no-method"
    );
    assert_eq!(
        runner_args(&options("all"), &[], &[root.to_path_buf()])
            .expect_err("scope")
            .code(),
        "java-test.scope-unknown"
    );
}

#[test]
fn java_comes_from_the_configuration_java_home_or_the_path() {
    let dir = tempfile::tempdir().expect("dir");
    let exe = if cfg!(windows) { "java.exe" } else { "java" };
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).expect("bin");
    std::fs::write(bin.join(exe), "").expect("java");
    let named = Options {
        jdk: dir.path().display().to_string(),
        ..Options::default()
    };
    assert_eq!(java(&named, None).expect("named"), bin.join(exe));
    let wrong = Options {
        jdk: "/no/such/jdk".into(),
        ..Options::default()
    };
    assert_eq!(
        java(&wrong, None).expect_err("wrong").code(),
        "java-test.jdk-invalid"
    );
    assert_eq!(
        java(&Options::default(), Some(dir.path())).expect("home"),
        bin.join(exe)
    );
    assert_eq!(
        java(&Options::default(), None).expect("path"),
        PathBuf::from("java")
    );
}

#[test]
fn the_answer_runs_the_runner_on_the_class_path() {
    let opts = Options {
        vm_options: vec!["-Xmx1g".into()],
        environment: vec!["A=1".into()],
        working_directory: " /w ".into(),
        ..Options::default()
    };
    let classpath = vec![PathBuf::from("/c"), PathBuf::from("/r.jar")];
    let launch = answer(
        &opts,
        Path::new("/jdk/bin/java"),
        &classpath,
        vec!["--class".into(), "a.B".into()],
    )
    .expect("answer");
    let joined = std::env::join_paths(&classpath)
        .expect("join")
        .to_string_lossy()
        .into_owned();
    assert_eq!(launch["command"], "/jdk/bin/java");
    assert_eq!(
        launch["args"],
        json!(["-Xmx1g", "-cp", joined, RUNNER, "--class", "a.B"])
    );
    assert_eq!(launch["env"], json!({ "A": "1" }));
    assert_eq!(launch["cwd"], "/w");

    let long: Vec<PathBuf> = (0..2000)
        .map(|i| PathBuf::from(format!("/lib/{i}.jar")))
        .collect();
    let launch = answer(&Options::default(), Path::new("java"), &long, Vec::new()).expect("long");
    assert_eq!(launch["args"], json!([RUNNER]));
    assert!(launch["env"]["CLASSPATH"].is_string());

    let bad = Options {
        environment: vec!["oops".into()],
        ..Options::default()
    };
    assert_eq!(
        answer(&bad, Path::new("java"), &[], Vec::new())
            .expect_err("env")
            .code(),
        "java-test.environment-invalid"
    );
}

#[test]
fn debugging_waits_for_the_debugger() {
    let debug = debug_answer(json!({ "command": "java", "args": ["-cp", "x"] }), 5005);
    assert_eq!(debug["request"], "attach");
    assert_eq!(debug["arguments"]["port"], 5005);
    assert_eq!(
        debug["launch"]["args"][0],
        "-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:5005"
    );
    assert_eq!(debug["waitFor"], super::DEBUG_READY);
}
