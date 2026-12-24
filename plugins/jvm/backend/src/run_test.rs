use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::{
    DEBUG_READY, Options, Wanted, answer, choose, classpath, debug_answer, free_port, module_of,
    remote_answer, wanted,
};
use crate::detect::{FoundJdk, Places, describe, detect};
use crate::requirements::{Requirement, Source};

fn url(path: &Path) -> String {
    format!("file://{}", path.display())
}

/// Two modules: `app` depends on `core`, a library at runtime and one for tests only.
fn model(root: &Path) -> Value {
    for dir in [
        "app/src/main/java/com/example",
        "app/target/classes",
        "core/target/classes",
    ] {
        fs::create_dir_all(root.join(dir)).expect("dir");
    }
    fs::write(
        root.join("app/src/main/java/com/example/Main.java"),
        "class Main {}",
    )
    .expect("write");
    let module = |name: &str, dependencies: Value| {
        json!({
            "kind": "java",
            "contentRoots": [{
                "path": url(&root.join(name)),
                "sourceRoots": [{ "path": url(&root.join(name).join("src/main/java")), "kind": "main" }],
            }],
            "dependencies": dependencies,
            "properties": { "java": { "output": url(&root.join(name).join("target/classes")), "languageLevel": "17" } },
        })
    };
    json!({
        "modules": {
            "parent": { "kind": "maven-aggregator", "dependencies": [] },
            "app": module("app", json!([
                { "target": { "kind": "sdk" }, "scope": "compile" },
                { "target": { "kind": "module", "name": "core" }, "scope": "compile" },
                { "target": { "kind": "library", "name": "lib" }, "scope": "runtime" },
                { "target": { "kind": "library", "name": "junit" }, "scope": "test" },
                { "target": { "kind": "library", "name": "servlet" }, "scope": "provided" },
            ])),
            "core": module("core", json!([
                { "target": { "kind": "library", "name": "lib" }, "scope": "compile" },
                { "target": { "kind": "library", "name": "util" }, "scope": "compile" },
            ])),
        },
        "libraries": {
            "lib": { "classes": [url(Path::new("/repo/lib.jar"))] },
            "util": { "classes": [url(Path::new("/repo/util.jar"))] },
            "junit": { "classes": [url(Path::new("/repo/junit.jar"))] },
            "servlet": { "classes": [url(Path::new("/repo/servlet.jar"))] },
        },
    })
}

#[test]
fn a_main_class_runs_on_its_modules_classpath() {
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    let model = model(root);
    assert_eq!(
        module_of(&model, "com.example.Main", "").expect("found"),
        "app"
    );
    assert_eq!(module_of(&model, "x.Y", "core").expect("named"), "core");
    assert_eq!(
        module_of(&model, "x.Y", "").expect_err("missing").code(),
        "run.class-not-found"
    );
    assert_eq!(
        module_of(&model, "x.Y", "nope")
            .expect_err("unknown")
            .code(),
        "run.module-unknown"
    );
    assert_eq!(
        classpath(&model, "app").expect("classpath"),
        [
            root.join("app/target/classes"),
            PathBuf::from("/repo/lib.jar"),
            root.join("core/target/classes"),
            PathBuf::from("/repo/util.jar"),
        ]
    );

    // Gradle's Kotlin plugin and resources have folders of their own.
    let mut apart = model.clone();
    let java = &mut apart["modules"]["core"]["properties"]["java"];
    java["output"] = json!(url(&root.join("core/none")));
    for name in ["kotlin", "resources"] {
        fs::create_dir_all(root.join("core/build").join(name)).expect("folder");
    }
    java["kotlinOutput"] = json!(url(&root.join("core/build/kotlin")));
    java["resourceOutput"] = json!(url(&root.join("core/build/resources")));
    assert_eq!(
        classpath(&apart, "app").expect("classpath")[2..4],
        ["kotlin", "resources"].map(|name| root.join("core/build").join(name))
    );

    fs::remove_dir_all(root.join("core/target")).expect("clean");
    let error = classpath(&model, "app").expect_err("not built");
    assert_eq!(error.code(), "run.not-built");
    let mut unknown = model.clone();
    unknown["modules"]["core"]["properties"] = json!({});
    assert_eq!(
        classpath(&unknown, "app").expect_err("no output").code(),
        "run.output-unknown"
    );
}

fn requirement(version: &str) -> Requirement {
    Requirement {
        kind: "jdk",
        version: version.into(),
        preferred_vendor: None,
        recommended: "21".into(),
        source: Source {
            file: "pom.xml".into(),
            detail: version.into(),
        },
    }
}

fn fake_jdk(root: &Path, name: &str, version: &str) -> FoundJdk {
    let home = root.join(name);
    let exe = std::env::consts::EXE_SUFFIX;
    fs::create_dir_all(home.join("bin")).expect("bin");
    fs::write(
        home.join("release"),
        format!("JAVA_VERSION=\"{version}\"\n"),
    )
    .expect("release");
    for program in ["java", "javac"] {
        fs::write(home.join("bin").join(format!("{program}{exe}")), "").expect("program");
    }
    describe(&home, "test").expect("jdk")
}

#[test]
fn the_jdk_is_the_newest_that_meets_the_project() {
    let dir = tempfile::tempdir().expect("temp");
    let found = vec![
        fake_jdk(dir.path(), "a", "17.0.9"),
        fake_jdk(dir.path(), "b", "21.0.1"),
        fake_jdk(dir.path(), "c", "17.0.12"),
        fake_jdk(dir.path(), "d", "11.0.2"),
    ];
    let home = |jdk: Option<&FoundJdk>| jdk.map(|j| j.home.file_name().expect("name").to_owned());
    assert_eq!(
        home(choose(&found, Wanted::Exactly(17), None)),
        Some("c".into())
    );
    assert_eq!(
        home(choose(&found, Wanted::AtLeast(11), None)),
        Some("b".into())
    );
    assert_eq!(home(choose(&found, Wanted::Exactly(8), None)), None);
    assert_eq!(
        home(choose(&found, Wanted::Any, Some(&dir.path().join("d")))),
        Some("d".into())
    );
    assert_eq!(home(choose(&found, Wanted::Any, None)), Some("b".into()));

    assert_eq!(
        wanted(&[requirement("17")], Some("11")),
        Wanted::Exactly(17)
    );
    assert_eq!(wanted(&[requirement(">=11")], None), Wanted::AtLeast(11));
    assert_eq!(wanted(&[], Some("1.8")), Wanted::AtLeast(8));
    assert_eq!(wanted(&[], None), Wanted::Any);
    assert_eq!(Wanted::Exactly(8).missing().code(), "run.no-jdk-exactly");
}

#[test]
fn the_answer_is_the_java_command() {
    let options = Options {
        main_class: "com.example.Main".into(),
        program_arguments: vec!["--port".into(), "80".into()],
        vm_options: vec!["-Xmx1g".into()],
        environment: vec!["A=1".into()],
        working_directory: "app".into(),
        ..Options::default()
    };
    let java = Path::new("/jdk/bin/java");
    let cp = [PathBuf::from("/a"), PathBuf::from("/b.jar")];
    let joined = std::env::join_paths(&cp)
        .expect("join")
        .to_string_lossy()
        .into_owned();
    assert_eq!(
        answer("application", &options, java, &cp).expect("answer"),
        json!({
            "command": "/jdk/bin/java",
            "args": ["-Xmx1g", "-cp", joined, "com.example.Main", "--port", "80"],
            "env": { "A": "1" },
            "cwd": "app",
        })
    );
    let long: Vec<PathBuf> = (0..800)
        .map(|i| PathBuf::from(format!("/repo/{i:04}/lib.jar")))
        .collect();
    let answered = answer("application", &options, java, &long).expect("long");
    assert!(
        answered["env"]["CLASSPATH"]
            .as_str()
            .is_some_and(|cp| cp.len() > 8_000)
    );
    assert!(
        !answered["args"]
            .as_array()
            .expect("args")
            .contains(&json!("-cp"))
    );

    let jar = Options {
        jar_path: "/p/app.jar".into(),
        ..Options::default()
    };
    assert_eq!(
        answer("jar", &jar, java, &[]).expect("jar")["args"],
        json!(["-jar", "/p/app.jar"])
    );
    assert_eq!(
        answer("jar", &Options::default(), java, &[])
            .expect_err("no jar")
            .code(),
        "run.no-jar"
    );
    assert_eq!(
        answer("application", &Options::default(), java, &[])
            .expect_err("no class")
            .code(),
        "run.no-main-class"
    );
    let bad = Options {
        environment: vec!["nope".into()],
        ..jar
    };
    assert_eq!(
        answer("jar", &bad, java, &[]).expect_err("env").code(),
        "run.environment-invalid"
    );
}

/// A real JDK of this machine, if there is one.
fn real_jdk() -> Option<FoundJdk> {
    detect(&Places::current())
        .into_iter()
        .find(|jdk| jdk.executables.contains_key("javac") && jdk.executables.contains_key("java"))
}

#[test]
fn a_built_main_class_runs() {
    let Some(jdk) = real_jdk() else {
        eprintln!("no JDK on this machine; skipped");
        return;
    };
    let dir = tempfile::tempdir().expect("temp");
    let root = dir.path();
    let model = model(root);
    let source = root.join("app/src/main/java/com/example/Main.java");
    fs::write(
        &source,
        "package com.example; public class Main { public static void main(String[] a) { System.out.println(\"hello \" + a[0]); } }",
    )
    .expect("write");
    let status = std::process::Command::new(&jdk.executables["javac"])
        .arg("-d")
        .arg(root.join("app/target/classes"))
        .arg(&source)
        .status()
        .expect("javac");
    assert!(status.success());
    let options = Options {
        main_class: "com.example.Main".into(),
        program_arguments: vec!["you".into()],
        ..Options::default()
    };
    let launch = answer(
        "application",
        &options,
        &jdk.executables["java"],
        &classpath(&model, "app").expect("classpath"),
    )
    .expect("answer");
    let args: Vec<String> = launch["args"]
        .as_array()
        .expect("args")
        .iter()
        .map(|a| a.as_str().expect("arg").to_string())
        .collect();
    let output = std::process::Command::new(launch["command"].as_str().expect("command"))
        .args(&args)
        .output()
        .expect("java");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "hello you");
}

#[test]
fn a_debugged_jvm_waits_for_the_debugger_on_a_free_port() {
    let port = free_port().expect("port");
    let launch = json!({ "command": "/jdk/bin/java", "args": ["-Xmx1g", "-cp", "out", "a.Main"] });
    let answer = debug_answer(launch, port);
    assert_eq!(answer["request"], json!("attach"));
    assert_eq!(answer["arguments"]["port"], json!(port));
    assert_eq!(answer["arguments"]["hostName"], json!("127.0.0.1"));
    assert_eq!(answer["waitFor"], json!(DEBUG_READY));
    let args = answer["launch"]["args"].as_array().expect("args");
    assert_eq!(
        args[0],
        json!(format!(
            "-agentlib:jdwp=transport=dt_socket,server=y,suspend=y,address=127.0.0.1:{port}"
        ))
    );
    assert_eq!(
        args[1..],
        [json!("-Xmx1g"), json!("-cp"), json!("out"), json!("a.Main")]
    );
    assert_eq!(answer["launch"]["command"], json!("/jdk/bin/java"));
}

#[test]
fn a_remote_jvm_is_attached_to_where_it_listens() {
    let answer = remote_answer(&json!({ "host": " build.example ", "port": 5005 })).expect("ok");
    assert_eq!(answer["request"], "attach");
    assert_eq!(answer["arguments"]["hostName"], "build.example");
    assert_eq!(answer["arguments"]["port"], 5005);
    assert!(answer.get("launch").is_none());
    for wrong in [
        json!({ "host": " ", "port": 5005 }),
        json!({ "host": "x", "port": 0 }),
        json!({ "host": "x", "port": 70000 }),
        json!({}),
    ] {
        assert_eq!(
            remote_answer(&wrong).expect_err("wrong").code(),
            "run.remote-invalid"
        );
    }
}
