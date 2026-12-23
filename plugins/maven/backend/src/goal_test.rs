use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use devforge_process_sdk::roots::Nested;
use serde_json::json;

use super::{
    Options, answer, arguments, build, debug_answer, fallback_java_home, from_window,
    java_home_for, make, maven, words, working_folder, wrapper,
};
use crate::window;

#[test]
fn goals_are_split_like_a_command_line() {
    assert_eq!(
        words("clean  install -U").expect("words"),
        ["clean", "install", "-U"]
    );
    assert_eq!(
        words(r#"exec:java "-Dexec.args=a b" -Dx='' "#).expect("quoted"),
        ["exec:java", "-Dexec.args=a b", "-Dx="]
    );
    assert!(words("  ").expect("none").is_empty());
    assert_eq!(
        words("say \"hi").expect_err("open").code(),
        "maven.goals-unclosed"
    );
}

#[test]
fn options_become_maven_arguments() {
    let options = Options {
        goals: "clean verify".into(),
        profiles: vec!["dev".into(), " !slow ".into(), String::new()],
        properties: vec!["env=test".into(), "quick".into()],
        offline: true,
        skip_tests: true,
        ..Options::default()
    };
    assert_eq!(
        arguments(&options).expect("args"),
        [
            "--offline",
            "-Pdev,!slow",
            "-Denv=test",
            "-Dquick",
            "-DskipTests",
            "clean",
            "verify"
        ]
    );
    let none = Options::default();
    assert_eq!(
        arguments(&none).expect_err("goals").code(),
        "maven.no-goals"
    );
    let bad = Options {
        goals: "x".into(),
        properties: vec!["=1".into()],
        ..Options::default()
    };
    assert_eq!(
        arguments(&bad).expect_err("property").code(),
        "maven.property-invalid"
    );
}

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, "").expect("file");
}

#[test]
fn maven_is_the_configured_one_then_the_wrapper_then_the_machine_s() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path().join("p");
    let module = project.join("core");
    fs::create_dir_all(&module).expect("module");
    let found = || Some(PathBuf::from("/usr/bin/mvn"));
    let options = Options::default();
    assert_eq!(
        maven(&project, &module, &options, found).expect("machine"),
        PathBuf::from("/usr/bin/mvn")
    );
    assert_eq!(
        maven(&project, &module, &options, || None)
            .expect_err("none")
            .code(),
        "maven.not-installed"
    );

    let script = project.join(if cfg!(windows) { "mvnw.cmd" } else { "mvnw" });
    touch(&script);
    assert_eq!(
        wrapper(&project, &module),
        None,
        "a script without its properties is not the wrapper"
    );
    touch(&project.join(".mvn/wrapper/maven-wrapper.properties"));
    assert_eq!(wrapper(&project, &module), Some(script.clone()));
    assert_eq!(
        maven(&project, &module, &options, found).expect("wrapper"),
        script
    );
    assert_eq!(wrapper(&module, &module), None, "not above the project");

    let home = dir.path().join("maven");
    let mvn = home
        .join("bin")
        .join(if cfg!(windows) { "mvn.cmd" } else { "mvn" });
    touch(&mvn);
    let named = Options {
        maven_home: home.display().to_string(),
        ..Options::default()
    };
    assert_eq!(maven(&project, &module, &named, found).expect("named"), mvn);
    let wrong = Options {
        maven_home: "/no/maven".into(),
        ..Options::default()
    };
    assert_eq!(
        maven(&project, &module, &wrong, found)
            .expect_err("wrong")
            .code(),
        "maven.home-invalid"
    );
}

#[test]
fn the_command_runs_in_the_working_folder_with_the_jdk_and_vm_options() {
    let project = Path::new("/p");
    let options = Options {
        goals: "package".into(),
        working_directory: "core".into(),
        vm_options: vec!["-Xmx1g".into(), "-Dx=1".into()],
        environment: vec!["A=1".into()],
        jdk: "/jdk".into(),
        ..Options::default()
    };
    let folder = working_folder(project, &options, Nested::default());
    assert_eq!(folder, PathBuf::from("/p/core"));
    assert_eq!(
        working_folder(project, &Options::default(), Nested::default()),
        PathBuf::from("/p")
    );
    let launch = answer(
        &options,
        Path::new("/m/bin/mvn"),
        &folder,
        Some(Path::new("/other")),
    )
    .expect("answer");
    assert_eq!(launch["command"], "/m/bin/mvn");
    assert_eq!(launch["args"], json!(["package"]));
    assert_eq!(launch["cwd"], json!(folder));
    assert_eq!(
        launch["env"],
        json!({ "A": "1", "JAVA_HOME": "/jdk", "MAVEN_OPTS": "-Xmx1g -Dx=1" })
    );
    let bad = Options {
        goals: "x".into(),
        environment: vec!["oops".into()],
        ..Options::default()
    };
    assert_eq!(
        answer(&bad, Path::new("mvn"), &folder, None)
            .expect_err("env")
            .code(),
        "maven.environment-invalid"
    );

    let debug = debug_answer(launch, 5005);
    assert_eq!(debug["request"], "attach");
    assert_eq!(
        debug["launch"]["env"]["MAVEN_OPTS"],
        "-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:5005 -Xmx1g -Dx=1"
    );
    let plain = debug_answer(json!({ "command": "mvn", "args": [], "env": {} }), 1);
    assert!(
        plain["launch"]["env"]["MAVEN_OPTS"]
            .as_str()
            .expect("opts")
            .starts_with("-agentlib:jdwp")
    );
}

#[test]
fn the_tool_window_runs_a_module_s_goals_with_its_choices() {
    let choices = window::Options {
        offline: true,
        profiles: BTreeMap::from([("dev".to_string(), true), ("slow".to_string(), false)]),
    };
    let project = Path::new("/p");
    let configuration = from_window(
        project,
        Path::new("/p/core/pom.xml"),
        "core",
        "clean install",
        &choices,
    );
    assert_eq!(
        configuration,
        json!({
            "name": "core [clean install]",
            "type": "goal",
            "options": {
                "goals": "clean install",
                "workingDirectory": "core",
                "profiles": ["dev", "!slow"],
                "offline": true,
            },
        })
    );
    let root = from_window(
        project,
        Path::new("/p/pom.xml"),
        "app",
        "verify",
        &window::Options::default(),
    );
    assert_eq!(root["options"]["workingDirectory"], "");
}

#[test]
fn a_jdk_is_set_when_the_inherited_one_is_not_a_jdk() {
    let dir = tempfile::tempdir().expect("dir");
    let jdk = dir.path().join("jdk");
    touch(
        &jdk.join("bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" }),
    );
    let other = dir.path().join("other-jdk");
    touch(
        &other
            .join("bin")
            .join(if cfg!(windows) { "java.exe" } else { "java" }),
    );
    assert_eq!(
        fallback_java_home(Some(&jdk), || Some(other.clone())),
        None,
        "kept"
    );
    assert_eq!(
        fallback_java_home(Some(Path::new("")), || Some(other.clone())),
        Some(other.clone())
    );
    assert_eq!(
        fallback_java_home(None, || Some(other.clone())),
        Some(other)
    );
    assert_eq!(
        fallback_java_home(None, || Some(dir.path().join("nothing"))),
        None
    );

    let options = Options {
        goals: "verify".into(),
        ..Options::default()
    };
    let launch = answer(&options, Path::new("mvn"), Path::new("/p"), Some(&jdk)).expect("answer");
    assert_eq!(launch["env"]["JAVA_HOME"], json!(jdk));
}

#[test]
fn without_a_working_folder_maven_runs_in_the_maven_project_below() {
    let dir = tempfile::tempdir().expect("temp");
    let backend = dir.path().join("backend");
    std::fs::create_dir_all(&backend).expect("dir");
    std::fs::write(backend.join("pom.xml"), "<project/>").expect("write");
    assert_eq!(
        working_folder(dir.path(), &Options::default(), Nested::default()),
        backend
    );
    std::fs::write(dir.path().join("pom.xml"), "<project/>").expect("write");
    assert_eq!(
        working_folder(dir.path(), &Options::default(), Nested::default()),
        dir.path().to_path_buf()
    );
}

#[test]
fn a_module_is_compiled_from_its_root_with_what_it_needs() {
    let roots = [PathBuf::from("/p/backend"), PathBuf::from("/p/tools")];
    let choices = window::Options {
        offline: true,
        profiles: BTreeMap::from([("dev".to_string(), true), ("prod".to_string(), false)]),
    };
    let made = build(&roots, Path::new("/p/backend/core/pom.xml"), true, &choices);
    assert_eq!(made.working_directory, "/p/backend");
    assert_eq!(
        arguments(&made).expect("arguments"),
        [
            "--offline",
            "-Pdev,!prod",
            "-q",
            "-pl",
            "core",
            "-am",
            "test-compile"
        ]
    );
    let made = build(
        &roots,
        Path::new("/p/tools/pom.xml"),
        false,
        &window::Options::default(),
    );
    assert_eq!(made.working_directory, "/p/tools");
    assert_eq!(arguments(&made).expect("arguments"), ["-q", "compile"]);
}

#[test]
fn a_whole_project_is_built_rebuilt_and_cleaned() {
    let choices = window::Options {
        offline: true,
        ..window::Options::default()
    };
    let args = |action| {
        let made = make(Path::new("/p"), action, &choices).expect("made");
        assert_eq!(made.working_directory, "/p");
        arguments(&made).expect("arguments")
    };
    assert_eq!(args("build"), ["--offline", "test-compile"]);
    assert_eq!(args("rebuild"), ["--offline", "clean", "test-compile"]);
    assert_eq!(args("clean"), ["--offline", "clean"]);
    assert!(make(Path::new("/p"), "deploy", &choices).is_none());
}

#[test]
fn a_projects_own_jdk_comes_first_and_a_downloaded_one_is_enough() {
    let dir = tempfile::tempdir().expect("temp");
    let jdk = |name: &str| {
        let home = dir.path().join(name);
        std::fs::create_dir_all(home.join("bin")).expect("bin");
        let java = if cfg!(windows) { "java.exe" } else { "java" };
        std::fs::write(home.join("bin").join(java), "").expect("java");
        home
    };
    let (bound, inherited, system, downloaded) = (
        jdk("bound"),
        jdk("inherited"),
        jdk("system"),
        jdk("downloaded"),
    );
    let gone = dir.path().join("gone");
    let choose = |own: Option<&PathBuf>, env: Option<&PathBuf>, machine: Option<&PathBuf>| {
        java_home_for(
            own.cloned(),
            env.map(PathBuf::as_path),
            || machine.cloned(),
            || vec![gone.clone(), downloaded.clone()],
        )
    };
    assert_eq!(
        choose(Some(&bound), Some(&inherited), Some(&system)),
        Some(bound)
    );
    assert_eq!(choose(Some(&gone), Some(&inherited), Some(&system)), None);
    assert_eq!(choose(None, None, Some(&system)), Some(system));
    assert_eq!(choose(None, None, None), Some(downloaded.clone()));
}
