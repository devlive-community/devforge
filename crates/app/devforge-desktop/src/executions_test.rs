use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(unix)]
use devforge_base::PluginId;
use serde_json::{Value, json};

#[cfg(unix)]
use super::Mode;
use super::{Executions, Launch, command_launch};
use crate::projects::Shell;
#[cfg(unix)]
use crate::run_configurations::{BuildAction, GROUP_TYPE, type_def};
use crate::run_configurations::{COMMAND_TYPE, Configuration, RunTypes, save};
use crate::sessions::Windows;
use crate::testing::FakeShell;

const WINDOW: &str = "project-1";

struct Fixture {
    dir: tempfile::TempDir,
    shell: Arc<FakeShell>,
    executions: Arc<Executions>,
    #[cfg(unix)]
    types: Arc<RunTypes>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert(WINDOW.into(), dir.path().to_path_buf());
    let types = Arc::new(RunTypes::default());
    let executions = Executions::new(
        Arc::clone(&types),
        Arc::clone(&shell) as Arc<dyn Shell>,
        Arc::new(Windows::default()),
    );
    Fixture {
        dir,
        shell,
        executions,
        #[cfg(unix)]
        types,
    }
}

fn until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn add(root: &Path, name: &str, options: Value) {
    let configuration = Configuration {
        name: name.into(),
        kind: COMMAND_TYPE.into(),
        options,
        ..Configuration::default()
    };
    save(root, &configuration, None).expect("save");
}

fn summary(f: &Fixture, id: u64) -> Value {
    f.executions
        .list(WINDOW)
        .into_iter()
        .find(|e| e["id"] == json!(id))
        .expect("execution")
}

fn finished(f: &Fixture, id: u64) -> Value {
    until("it finishes", || {
        let state = summary(f, id)["state"].clone();
        state == json!("exited") || state == json!("failed")
    });
    summary(f, id)
}

#[cfg(unix)]
fn text(f: &Fixture, id: u64, stream: &str) -> String {
    let output = f.executions.output(id).expect("output");
    output["chunks"]
        .as_array()
        .expect("chunks")
        .iter()
        .filter(|c| c["stream"] == json!(stream))
        .map(|c| c["text"].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn the_command_type_runs_a_program_in_the_project() {
    let root = Path::new("/project");
    let launch = command_launch(
        root,
        &json!({
            "program": " java ", "arguments": ["-jar", "my app.jar"],
            "workingDirectory": "build", "environment": ["A=1", "B=x=y"]
        }),
    )
    .expect("launch");
    assert_eq!(
        launch,
        Launch {
            program: "java".into(),
            args: vec!["-jar".into(), "my app.jar".into()],
            cwd: root.join("build"),
            env: [("A".into(), "1".into()), ("B".into(), "x=y".into())].into(),
        }
    );
    assert_eq!(launch.command_line(), "java -jar \"my app.jar\"");
    assert_eq!(
        command_launch(root, &json!({ "program": "x" }))
            .expect("plain")
            .cwd,
        root
    );
    let bad = command_launch(root, &json!({ "program": "x", "environment": ["nope"] }));
    assert_eq!(
        bad.expect_err("bad").code(),
        "run.command.environment-invalid"
    );
}

#[cfg(unix)]
#[test]
fn output_and_the_exit_code_are_kept() {
    let f = fixture();
    add(
        f.dir.path(),
        "Hello",
        json!({ "program": "sh", "arguments": ["-c", "echo out; echo err >&2; printf 'caf\\303\\251'; exit 3"] }),
    );
    let started = f
        .executions
        .start(WINDOW, "Hello", false, &[])
        .expect("start");
    let id = started["id"].as_u64().expect("id");
    let done = finished(&f, id);
    assert_eq!(done["state"], json!("exited"));
    assert_eq!(done["exitCode"], json!(3));
    assert_eq!(done["stopped"], json!(false));
    assert_eq!(text(&f, id, "stdout"), "out\ncafé");
    assert_eq!(text(&f, id, "stderr"), "err\n");
    assert!(text(&f, id, "command").starts_with("sh -c "));

    // Running it again replaces the finished run.
    let again = f
        .executions
        .start(WINDOW, "Hello", false, &[])
        .expect("again");
    finished(&f, again["id"].as_u64().expect("id"));
    assert_eq!(f.executions.list(WINDOW).len(), 1);
    assert!(f.executions.list("other").is_empty());
}

#[cfg(unix)]
#[test]
fn input_reaches_the_process_and_stopping_ends_it() {
    let f = fixture();
    add(
        f.dir.path(),
        "Echo",
        json!({ "program": "sh", "arguments": ["-c", "read line; echo got $line; sleep 30"] }),
    );
    let id = f
        .executions
        .start(WINDOW, "Echo", false, &[])
        .expect("start")["id"]
        .as_u64()
        .expect("id");
    until("it runs", || summary(&f, id)["state"] == json!("running"));
    f.executions.input(id, "hi\n").expect("input");
    until("it answers", || text(&f, id, "stdout") == "got hi\n");
    f.executions.stop(id).expect("stop");
    let done = finished(&f, id);
    assert_eq!(done["stopped"], json!(true));
    assert_eq!(done["signal"], json!(15));
    assert_eq!(
        f.executions.input(id, "x").expect_err("closed").code(),
        "run.input.closed"
    );
    f.executions.close(id).expect("close");
    assert!(f.executions.list(WINDOW).is_empty());
}

#[test]
fn a_program_that_cannot_start_fails_the_run() {
    let f = fixture();
    add(
        f.dir.path(),
        "Missing",
        json!({ "program": "devforge-no-such-program" }),
    );
    let id = f
        .executions
        .start(WINDOW, "Missing", false, &[])
        .expect("start")["id"]
        .as_u64()
        .expect("id");
    let done = finished(&f, id);
    assert_eq!(done["state"], json!("failed"));
    assert_eq!(done["error"]["code"], json!("run.start.failed"));
    assert_eq!(
        f.executions
            .start(WINDOW, "Nope", false, &[])
            .expect_err("unknown")
            .code(),
        "run.configuration.unknown"
    );
    assert_eq!(
        f.executions
            .start("welcome", "Missing", false, &[])
            .expect_err("no project")
            .code(),
        "run.project.none"
    );
}

#[cfg(unix)]
#[test]
fn a_plugin_type_is_started_by_its_code() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "app", "title": "t", "impl": "runner", "schema": { "type": "object" } }),
        )
        .expect("type"),
    );
    let project = f.dir.path().to_path_buf();
    f.executions
        .set_caller(move |plugin, implementation, method, args, _timeout| {
            assert_eq!(plugin, &PluginId::parse("com.example.sample").expect("id"));
            assert_eq!((implementation, method), ("runner", "launch"));
            assert_eq!(args["project"], json!(project));
            assert_eq!(args["configuration"]["options"]["who"], json!("you"));
            Ok(json!({
                "command": "sh",
                "args": ["-c", "echo hello $WHO; pwd"],
                "env": { "WHO": args["configuration"]["options"]["who"] },
            }))
        });
    let configuration = Configuration {
        name: "App".into(),
        kind: "com.example.sample/app".into(),
        options: json!({ "who": "you" }),
        ..Configuration::default()
    };
    save(f.dir.path(), &configuration, None).expect("save");
    let id = f
        .executions
        .start(WINDOW, "App", false, &[])
        .expect("start")["id"]
        .as_u64()
        .expect("id");
    assert_eq!(finished(&f, id)["exitCode"], json!(0));
    let out = text(&f, id, "stdout");
    let cwd = std::fs::canonicalize(f.dir.path()).expect("canonical");
    assert_eq!(out, format!("hello you\n{}\n", cwd.display()));
}

#[cfg(unix)]
#[test]
fn a_plugin_runs_a_configuration_of_its_own_type_without_saving_it() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "goal", "title": "t", "impl": "runner", "schema": { "type": "object" } }),
        )
        .expect("type"),
    );
    f.executions
        .set_caller(|_plugin, _implementation, _method, args, _timeout| {
            Ok(json!({ "command": "sh", "args": ["-c", format!("echo {}", args["configuration"]["options"]["goal"].as_str().unwrap_or_default())] }))
        });
    let own = PluginId::parse("com.example.sample").expect("id");
    let started = f
        .executions
        .plugin_request(
            &own,
            "run/start",
            json!({ "window": WINDOW, "configuration": { "name": "verify", "type": "goal", "options": { "goal": "verify" } } }),
        )
        .expect("start");
    assert_eq!(started["name"], "verify");
    let id = started["id"].as_u64().expect("id");
    assert_eq!(finished(&f, id)["exitCode"], json!(0));
    assert_eq!(text(&f, id, "stdout"), "verify\n");
    assert!(
        crate::run_configurations::find(f.dir.path(), "verify").is_err(),
        "nothing is saved"
    );

    let other = PluginId::parse("com.example.other").expect("id");
    let refused = f
        .executions
        .plugin_request(
            &other,
            "run/start",
            json!({ "window": WINDOW, "configuration": { "name": "x", "type": "com.example.sample/goal" } }),
        )
        .expect_err("not its type");
    assert_eq!(refused.code(), "run.type.not-own");
    let unknown = f
        .executions
        .plugin_request(
            &other,
            "run/start",
            json!({ "window": WINDOW, "configuration": { "name": "x", "type": "goal" } }),
        )
        .expect_err("unknown");
    assert_eq!(unknown.code(), "run.type.unknown");
}

#[cfg(unix)]
#[test]
fn a_types_code_tells_what_the_threads_of_its_program_do() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    for (id, threads) in [("app", true), ("plain", false)] {
        let payload = json!({ "id": id, "title": "t", "impl": "runner", "threads": threads,
            "schema": { "type": "object" } });
        f.types.add(type_def(&manifest, &payload).expect("type"));
    }
    f.executions
        .set_caller(|_plugin, _implementation, method, args, _timeout| {
            Ok(match method {
                "threads" => {
                    json!({ "text": format!("{} {}", args["program"], args["pid"].is_u64()) })
                }
                _ => json!({ "command": "/bin/sh", "args": ["-c", "read line"] }),
            })
        });
    let own = PluginId::parse("com.example.sample").expect("id");
    let start = |kind: &str| {
        let started = f
            .executions
            .plugin_request(
                &own,
                "run/start",
                json!({ "window": WINDOW, "configuration": { "name": kind, "type": kind } }),
            )
            .expect("start");
        assert_eq!(started["threads"], json!(kind == "app"));
        started["id"].as_u64().expect("id")
    };
    let (app, plain) = (start("app"), start("plain"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let told = loop {
        match f.executions.threads(app) {
            Ok(told) => break told,
            Err(error) => assert_eq!(error.code(), "run.threads.not-running"),
        }
        assert!(std::time::Instant::now() < deadline, "it never ran");
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    assert_eq!(told["text"], "\"/bin/sh\" true");
    let refused = f.executions.threads(plain).expect_err("cannot tell");
    assert_eq!(refused.code(), "run.threads.unsupported");
    f.executions.input(app, "\n").expect("input");
    finished(&f, app);
    let ended = f.executions.threads(app).expect_err("ended");
    assert_eq!(ended.code(), "run.threads.not-running");
    f.executions.stop(plain).expect("stop");
}

#[cfg(unix)]
#[test]
fn a_test_type_reports_its_tests_as_a_tree() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n",
    )
    .expect("manifest");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "tests", "title": "t", "impl": "runner", "tests": true,
                "schema": { "type": "object" } }),
        )
        .expect("type"),
    );
    let asked = Arc::new(std::sync::Mutex::new(Vec::<Value>::new()));
    let kept = Arc::clone(&asked);
    f.executions
        .set_caller(move |_plugin, implementation, method, args, _timeout| {
            kept.lock().expect("lock").push(json!([method, args]));
            match (implementation, method) {
                ("runner", "launch") => Ok(json!({
                    "command": "sh",
                    "args": ["-c", concat!(
                        "echo '##devforge-test {\"event\":\"started\",\"id\":\"s\",\"name\":\"S\",\"kind\":\"suite\"}';",
                        "printf 'out ';",
                        "echo '##devforge-test {\"event\":\"started\",\"id\":\"t\",\"parent\":\"s\",\"name\":\"T\",\"kind\":\"test\",\"location\":{\"class\":\"a.S\"}}';",
                        "echo 'line';",
                        "echo '##devforge-test {\"event\":\"finished\",\"id\":\"t\",\"status\":\"failed\",\"message\":\"m\",\"expected\":\"1\",\"actual\":\"2\"}'",
                    )],
                })),
                ("runner", "locate") => Ok(json!({ "path": "/src/a/S.java", "line": 3 })),
                other => panic!("unexpected call {other:?}"),
            }
        });
    save(
        f.dir.path(),
        &Configuration {
            name: "Tests".into(),
            kind: "com.example.sample/tests".into(),
            options: json!({}),
            ..Configuration::default()
        },
        None,
    )
    .expect("save");
    let started = f
        .executions
        .start(WINDOW, "Tests", false, &["t".to_string()])
        .expect("start");
    assert_eq!(started["tests"], json!(true));
    let id = started["id"].as_u64().expect("id");
    finished(&f, id);
    assert_eq!(text(&f, id, "stdout"), "out line\n");
    let nodes = f.executions.tests(id).expect("tests")["nodes"].clone();
    assert_eq!(nodes[0]["id"], "s");
    assert_eq!(nodes[0]["status"], "aborted", "never finished");
    assert_eq!(nodes[1]["parent"], "s");
    assert_eq!(nodes[1]["status"], "failed");
    assert_eq!(nodes[1]["actual"], "2");
    assert_eq!(asked.lock().expect("lock")[0][1]["tests"], json!(["t"]));

    let found = f
        .executions
        .locate(id, &nodes[1]["location"])
        .expect("locate");
    assert_eq!(found["line"], 3);
    assert_eq!(
        asked.lock().expect("lock")[1][1]["location"],
        json!({ "class": "a.S" })
    );
}

#[cfg(unix)]
#[test]
fn a_field_offers_the_choices_its_type_code_gives() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "app", "title": "t", "impl": "runner", "schema": {
                "type": "object",
                "properties": {
                    "mainClass": { "type": "string", "x-choices": "provider" },
                    "other": { "type": "string" },
                },
            }}),
        )
        .expect("type"),
    );
    let project = f.dir.path().to_path_buf();
    f.executions
        .set_caller(move |_plugin, implementation, method, args, _timeout| {
            assert_eq!((implementation, method), ("runner", "choices"));
            assert_eq!(args["project"], json!(project));
            assert_eq!(args["key"], json!("mainClass"));
            assert_eq!(args["options"]["module"], json!("app"));
            Ok(json!({ "choices": [
                { "value": "a.Main", "detail": "app" },
                { "value": "" },
                { "label": "no value" },
                { "value": "b.Tool", "label": 3 },
            ]}))
        });
    let choices = f
        .executions
        .choices(
            WINDOW,
            "com.example.sample/app",
            "mainClass",
            &json!({ "module": "app" }),
        )
        .expect("choices");
    assert_eq!(
        choices,
        json!([
            { "value": "a.Main", "label": null, "detail": "app" },
            { "value": "b.Tool", "label": null, "detail": null },
        ]),
        "choices without a value are dropped, and only text is kept"
    );
    assert_eq!(
        f.executions
            .choices(WINDOW, "com.example.sample/app", "other", &json!({}))
            .expect("none"),
        json!([]),
        "a field that names no provider offers nothing"
    );
    let unknown = f
        .executions
        .choices(WINDOW, "com.example.sample/none", "mainClass", &json!({}))
        .expect_err("unknown type");
    assert_eq!(unknown.code(), "run.type-unknown");
}

#[test]
fn a_picked_path_is_relative_to_the_project_inside_it() {
    let f = fixture();
    *f.shell.pick.lock().expect("pick") = Some(f.dir.path().join("build").join("out"));
    assert_eq!(
        f.executions.pick(WINDOW, "directory").expect("picked"),
        json!("build/out")
    );
    *f.shell.pick.lock().expect("pick") = Some(Path::new("/elsewhere/tool.jar").to_path_buf());
    assert_eq!(
        f.executions.pick(WINDOW, "file").expect("picked"),
        json!("/elsewhere/tool.jar")
    );
    assert_eq!(
        f.executions.pick(WINDOW, "file").expect("cancelled"),
        Value::Null
    );
    assert_eq!(
        f.executions.pick(WINDOW, "image").expect_err("kind").code(),
        "run.pick.invalid"
    );
    assert_eq!(
        f.executions
            .pick("no-window", "file")
            .expect_err("no project")
            .code(),
        "run.project.none"
    );
}

#[cfg(unix)]
#[test]
fn what_is_at_a_place_runs_as_a_temporary_configuration_until_saved() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    for (id, tests) in [("app", false), ("check", true)] {
        f.types.add(
            type_def(
                &manifest,
                &json!({ "id": id, "title": "t", "impl": id, "schema": { "type": "object" }, "produces": true, "tests": tests }),
            )
            .expect("type"),
        );
    }
    let asked = Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen = Arc::clone(&asked);
    f.executions
        .set_caller(move |_plugin, implementation, method, args, _timeout| {
            if method == "produce" {
                seen.lock().expect("asked").push(implementation.to_string());
                // The test type has nothing on line 0; the application type runs the file.
                return Ok(match (implementation, args["line"].as_u64()) {
                    ("check", Some(0)) => Value::Null,
                    ("check", _) => json!({ "name": "MainTest", "options": { "what": "test" } }),
                    _ => json!({ "name": "Main", "options": { "what": args["text"] } }),
                });
            }
            Ok(json!({ "command": "sh", "args": ["-c", format!("echo {}", args["configuration"]["options"]["what"].as_str().unwrap_or_default())] }))
        });
    let file = f.dir.path().join("Main.java");
    let started = f
        .executions
        .start_here(WINDOW, &file, "main", 0, None, false)
        .expect("runs");
    assert_eq!(started["configuration"], "Main");
    assert_eq!(
        *asked.lock().expect("asked"),
        ["check", "app"],
        "test types are asked first"
    );
    let id = started["execution"]["id"].as_u64().expect("id");
    assert_eq!(finished(&f, id)["exitCode"], json!(0));
    assert_eq!(text(&f, id, "stdout"), "main\n");

    let listing = f.executions.listing(f.dir.path());
    assert!(listing.configurations.is_empty(), "nothing is written");
    assert_eq!(listing.temporary.len(), 1);
    // A temporary configuration runs by name too.
    f.executions
        .start(WINDOW, "Main", false, &[])
        .expect("by name");

    // Inside a test the test type wins.
    let test = f
        .executions
        .start_here(WINDOW, &file, "main", 3, None, false)
        .expect("test");
    assert_eq!(test["configuration"], "MainTest");
    let names: Vec<String> = f
        .executions
        .listing(f.dir.path())
        .temporary
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["MainTest", "Main"], "newest first");

    // Once saved, the same place runs the saved one, and it is no longer temporary.
    save(
        f.dir.path(),
        &f.executions.temporaries(f.dir.path())[1],
        None,
    )
    .expect("save");
    let again = f
        .executions
        .start_here(WINDOW, &file, "main", 0, None, false)
        .expect("again");
    assert_eq!(again["configuration"], "Main");
    let listing = f.executions.listing(f.dir.path());
    assert_eq!(listing.configurations.len(), 1);
    assert!(listing.temporary.iter().all(|c| c.name != "Main"));
}

#[test]
fn nothing_to_run_at_a_place_says_so() {
    let f = fixture();
    f.executions
        .set_caller(|_plugin, _implementation, _method, _args, _timeout| Ok(Value::Null));
    let refused = f
        .executions
        .start_here(WINDOW, &f.dir.path().join("notes.txt"), "", 0, None, false)
        .expect_err("nothing");
    assert_eq!(refused.code(), "run.here.nothing");
}

#[cfg(unix)]
#[test]
fn the_lines_that_run_are_told_and_the_type_chosen_runs() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    let payload = |id: &str, tests: bool| json!({ "id": id, "title": "t", "impl": id, "schema": { "type": "object" }, "produces": true, "places": [".java"], "tests": tests });
    for (id, tests) in [("app", false), ("check", true), ("broken", false)] {
        f.types
            .add(type_def(&manifest, &payload(id, tests)).expect("type"));
    }
    let mut lone = payload("lone", false);
    lone["produces"] = json!(false);
    assert!(type_def(&manifest, &lone).is_err(), "places needs produces");
    f.executions
        .set_caller(|_plugin, implementation, method, _args, _timeout| {
            Ok(match (method, implementation) {
                ("places", "broken") => json!({}),
                ("places", "app") => json!({ "places": [{ "line": 4, "name": "Main" }, { "line": 1, "name": "Main" }] }),
                ("places", _) => json!({ "places": [{ "line": 1, "name": "All", "location": { "class": "All" } }] }),
                ("produce", "app") => json!({ "name": "Main" }),
                ("produce", _) => json!({ "name": "All" }),
                _ => json!({ "command": "true" }),
            })
        });
    let file = f.dir.path().join("Main.JAVA");
    let places = f.executions.places(WINDOW, &file, "").expect("places");
    let told: Vec<(usize, &str, bool)> = places
        .iter()
        .map(|p| (p.line, p.name.as_str(), p.tests))
        .collect();
    assert_eq!(
        told,
        [(1, "All", true), (1, "Main", false), (4, "Main", false)]
    );
    assert_eq!(places[0].location, Some(json!({ "class": "All" })));
    assert_eq!(places[1].location, None);
    let other = f.dir.path().join("notes.txt");
    assert!(
        f.executions
            .places(WINDOW, &other, "")
            .expect("other")
            .is_empty()
    );

    let started = f
        .executions
        .start_here(WINDOW, &file, "", 1, Some(&places[1].kind), false)
        .expect("runs");
    assert_eq!(
        started["configuration"], "Main",
        "though the test type is first"
    );
}

#[cfg(unix)]
#[test]
fn what_runs_is_built_first_and_a_failed_build_ends_the_run() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "app", "title": "t", "impl": "app", "schema": { "type": "object" }, "builds": true }),
        )
        .expect("type"),
    );
    let system = crate::run_configurations::build_system(
        &manifest.plugin.id,
        &json!({ "id": "make", "impl": "make" }),
    );
    f.types.add_build_system(system.expect("build system"));
    f.executions
        .set_caller(|_plugin, implementation, method, args, _timeout| {
            let script = |script: &str| json!({ "command": "sh", "args": ["-c", script] });
            let options = &args["configuration"]["options"];
            Ok(match (implementation, method) {
                ("app", "module") => json!({
                    "module": { "properties": { "make": { "script": options["build"] } } },
                    "tests": true,
                }),
                ("make", "build") => {
                    assert_eq!(args["tests"], true);
                    if args["module"]["properties"]["make"]["script"] == "no make" {
                        return Err(devforge_base::Error::new("make.not-installed"));
                    }
                    script(
                        args["module"]["properties"]["make"]["script"]
                            .as_str()
                            .unwrap_or_default(),
                    )
                }
                _ => script("echo ran; cat built"),
            })
        });
    let build = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let chosen = Arc::clone(&build);
    f.executions
        .set_before(move |_project| Ok(chosen.load(std::sync::atomic::Ordering::SeqCst)));
    let run = |name: &str, script: &str| {
        let configuration = Configuration {
            name: name.into(),
            kind: f.types.list().last().expect("added")["id"]
                .as_str()
                .expect("type")
                .into(),
            options: json!({ "build": script }),
            ..Configuration::default()
        };
        save(f.dir.path(), &configuration, None).expect("save");
        let started = f.executions.start(WINDOW, name, false, &[]).expect("start");
        started["id"].as_u64().expect("id")
    };

    let id = run("good", "echo building; echo fresh > built");
    assert_eq!(finished(&f, id)["exitCode"], 0);
    assert_eq!(text(&f, id, "stdout"), "building\nran\nfresh\n");

    let id = run("bad", "echo broken >&2; exit 3");
    let ended = finished(&f, id);
    assert_eq!(ended["error"]["code"], "run.build.failed");
    assert_eq!(text(&f, id, "stderr"), "broken\n");
    assert_eq!(text(&f, id, "stdout"), "", "nothing ran");

    let id = run("without", "no make");
    let ended = finished(&f, id);
    assert_eq!(ended["error"]["code"], "make.not-installed");
    let speaker = &ended["error"]["params"]["plugin"];
    assert_eq!(speaker, "com.example.sample", "whose words to show");

    let id = run("slow", "echo started; sleep 30");
    until("it builds", || text(&f, id, "stdout") == "started\n");
    f.executions.stop(id).expect("stop");
    let ended = finished(&f, id);
    assert_eq!(ended["error"], Value::Null, "stopped, not failed");
    assert_eq!(text(&f, id, "stdout"), "started\n", "nothing ran");

    build.store(false, std::sync::atomic::Ordering::SeqCst);
    let id = run("off", "echo building");
    finished(&f, id);
    assert_eq!(text(&f, id, "stdout"), "ran\nfresh\n");
}

#[cfg(unix)]
#[test]
fn a_project_is_built_by_each_build_system_until_one_fails() {
    let f = fixture();
    let plugin = devforge_base::PluginId::parse("com.example.sample").expect("id");
    let add = |payload: Value| {
        let system = crate::run_configurations::build_system(&plugin, &payload);
        f.types.add_build_system(system.expect("build system"));
    };
    let failed = |id| finished(&f, id)["error"]["code"].clone();
    let make = |action| {
        let made = f.executions.make(WINDOW, action, None).expect("make");
        assert_eq!(made["build"], json!(action));
        made["id"].as_u64().expect("id")
    };
    f.executions
        .set_caller(|_plugin, implementation, method, args, _timeout| {
            assert_eq!(method, "make");
            let steps: &[&str] = match (implementation, args["action"].as_str()) {
                ("one", Some("build")) => &["echo a", "echo b"],
                ("two", Some("build")) => &["echo c"],
                ("one", Some("rebuild")) => &["exit 2", "echo never"],
                ("one", Some("clean")) => &["echo started; sleep 30", "echo never"],
                _ => return Ok(Value::Null),
            };
            let steps: Vec<Value> = steps
                .iter()
                .map(|step| json!({ "command": "sh", "args": ["-c", step] }))
                .collect();
            Ok(json!({ "steps": steps }))
        });
    assert_eq!(failed(make(BuildAction::Build)), "run.build.nothing");

    let all = json!(["build", "rebuild", "clean"]);
    add(json!({ "id": "one", "impl": "one", "actions": all }));
    add(json!({ "id": "two", "impl": "two", "actions": ["build"] }));
    add(json!({ "id": "old", "impl": "old" }));
    let id = make(BuildAction::Build);
    assert_eq!(finished(&f, id)["exitCode"], 0);
    assert_eq!(text(&f, id, "stdout"), "a\nb\nc\n");

    let id = make(BuildAction::Rebuild);
    assert_eq!(failed(id), "run.build.failed");
    assert_eq!(text(&f, id, "stdout"), "");

    let id = make(BuildAction::Clean);
    until("it cleans", || text(&f, id, "stdout") == "started\n");
    let again = f.executions.make(WINDOW, BuildAction::Build, None);
    assert_eq!(
        again.expect_err("one at a time").code(),
        "run.build.running"
    );
    f.executions.stop(id).expect("stop");
    let ended = finished(&f, id);
    assert_eq!(
        (&ended["error"], &ended["exitCode"]),
        (&Value::Null, &Value::Null)
    );
    assert_eq!(text(&f, id, "stdout"), "started\n", "the rest did not run");
}

#[cfg(unix)]
#[test]
fn a_check_builds_what_it_needs_compiled_and_runs_every_tool() {
    let f = fixture();
    let plugin = devforge_base::PluginId::parse("com.example.sample").expect("id");
    let add = |payload: Value| {
        let system = crate::run_configurations::build_system(&plugin, &payload);
        f.types.add_build_system(system.expect("build system"));
    };
    f.executions
        .set_caller(|_plugin, implementation, _method, _args, _timeout| {
            let (step, compiled) = match implementation {
                "maven" => ("echo built", false),
                "style" => ("echo style; exit 1", false),
                "bugs" => ("echo bugs", true),
                _ => return Ok(json!({ "steps": [], "compiled": true })),
            };
            Ok(json!({
                "steps": [{ "command": "sh", "args": ["-c", step] }],
                "compiled": compiled,
            }))
        });
    let check = || {
        let made = f
            .executions
            .make(WINDOW, BuildAction::Check, None)
            .expect("make");
        made["id"].as_u64().expect("id")
    };
    add(json!({ "id": "maven", "impl": "maven", "actions": ["build"] }));
    add(json!({ "id": "off", "impl": "off", "actions": ["check"] }));
    assert_eq!(
        finished(&f, check())["error"]["code"],
        json!("run.check.nothing")
    );

    add(json!({ "id": "style", "impl": "style", "actions": ["check"] }));
    let id = check();
    assert_eq!(finished(&f, id)["error"]["code"], json!("run.check.failed"));
    assert_eq!(text(&f, id, "stdout"), "style\n", "nothing to compile for");

    add(json!({ "id": "bugs", "impl": "bugs", "actions": ["check"] }));
    let id = check();
    assert_eq!(finished(&f, id)["error"]["code"], json!("run.check.failed"));
    assert_eq!(text(&f, id, "stdout"), "built\nstyle\nbugs\n");
}

#[cfg(unix)]
#[test]
fn a_measured_run_is_reported_once_it_ends() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "app", "title": "t", "impl": "app", "schema": { "type": "object" } }),
        )
        .expect("type"),
    );
    let kind = f.types.list().last().expect("added")["id"]
        .as_str()
        .expect("type")
        .to_string();
    let configuration = Configuration {
        name: "Main".into(),
        kind: kind.clone(),
        options: json!({}),
        ..Configuration::default()
    };
    save(f.dir.path(), &configuration, None).expect("save");
    let unmeasured = f.executions.start(WINDOW, "Main", Mode::Coverage, &[]);
    assert_eq!(
        unmeasured.expect_err("refused").code(),
        "run.coverage.unsupported"
    );
    let payload = json!({ "id": "c", "impl": "cover", "types": [kind] });
    let measurer = crate::coverage::measurer(&manifest.plugin.id, &payload);
    f.types.add_measurer(measurer.expect("measurer"));
    let source = f.dir.path().join("a.sample");
    std::fs::write(&source, "x\n").expect("write");
    let file = source.clone();
    f.executions
        .set_caller(move |_plugin, implementation, method, args, _timeout| {
            Ok(match (implementation, method) {
                ("cover", "attach") => {
                    let mut launch = args["launch"].clone();
                    launch["env"]["MEASURED"] = json!("yes");
                    json!({ "launch": launch, "data": { "record": 5 } })
                }
                ("cover", "report") => {
                    assert_eq!(args["data"]["record"], 5);
                    json!({ "files": [{ "path": file, "covered": [1], "missed": [2, 3] }] })
                }
                _ => json!({ "command": "sh", "args": ["-c", "echo measured=$MEASURED"] }),
            })
        });
    let started = f
        .executions
        .start(WINDOW, "Main", Mode::Coverage, &[])
        .expect("start");
    assert_eq!(started["coverage"], true);
    let id = started["id"].as_u64().expect("id");
    finished(&f, id);
    assert_eq!(text(&f, id, "stdout"), "measured=yes\n");
    until("it is reported", || {
        !f.executions.coverage.summary(WINDOW).is_null()
    });
    let summary = f.executions.coverage.summary(WINDOW);
    assert_eq!(summary["files"][0]["missed"], 2);
    let lines = f.executions.coverage.lines(WINDOW, &source);
    assert_eq!(lines.expect("lines").covered, [1]);
}

#[cfg(unix)]
#[test]
fn the_module_of_a_file_is_built_by_its_build_system() {
    let f = fixture();
    let plugin = devforge_base::PluginId::parse("com.example.sample").expect("id");
    let payload = json!({ "id": "sample", "impl": "one" });
    let system = crate::run_configurations::build_system(&plugin, &payload);
    f.types.add_build_system(system.expect("build system"));
    f.executions.set_modules(|_root, path| {
        path.ends_with("A.java")
            .then(|| json!({ "name": "core", "properties": { "sample": {} } }))
    });
    f.executions
        .set_caller(|_plugin, _implementation, method, args, _timeout| {
            assert_eq!((method, &args["tests"]), ("build", &json!(true)));
            let step = format!("echo {}", args["module"]["name"].as_str().expect("name"));
            Ok(json!({ "command": "sh", "args": ["-c", step] }))
        });
    let make = |path: &str| {
        f.executions
            .make(WINDOW, BuildAction::Module, Some(Path::new(path)))
    };
    let made = make("/p/A.java").expect("made");
    assert_eq!(made["build"], "module");
    let id = made["id"].as_u64().expect("id");
    assert_eq!(finished(&f, id)["exitCode"], 0);
    assert_eq!(text(&f, id, "stdout"), "core\n");
    let error = make("/p/B.txt").expect_err("of no module");
    assert_eq!(error.code(), "run.build.no-module");
}

#[cfg(unix)]
#[test]
fn a_program_tells_where_it_listens() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    let payload = |addresses: Value| json!({ "id": "app", "title": "t", "impl": "app", "schema": { "type": "object" }, "addresses": addresses });
    assert!(type_def(&manifest, &payload(json!(["port \\d+"]))).is_err());
    let def = type_def(&manifest, &payload(json!([r"on port (?P<port>\d+)"]))).expect("type");
    f.types.add(def);
    f.executions
        .set_caller(|_plugin, _implementation, _method, _args, _timeout| {
            Ok(json!({ "command": "sh", "args": ["-c", "echo up on port 8081; read line"] }))
        });
    let own = PluginId::parse("com.example.sample").expect("id");
    let ask = |method: &str, params: Value| {
        f.executions
            .plugin_request(&own, method, params)
            .expect("answer")
    };
    let started = ask(
        "run/start",
        json!({ "window": WINDOW, "configuration": { "name": "Shop", "type": "app" } }),
    );
    assert_eq!(started["addresses"], json!([]));
    let id = started["id"].as_u64().expect("id");
    until("it listens", || {
        summary(&f, id)["addresses"] == json!(["http://localhost:8081"])
    });
    let running = ask("run/running", json!({ "project": f.dir.path() }));
    assert_eq!(running["running"][0]["name"], "Shop");
    assert_eq!(running["running"][0]["type"], "com.example.sample/app");
    assert_eq!(
        running["running"][0]["addresses"],
        json!(["http://localhost:8081"])
    );
    let elsewhere = ask("run/running", json!({ "project": "/elsewhere" }));
    assert_eq!(elsewhere, json!({ "running": [] }));

    f.executions.input(id, "\n").expect("input");
    finished(&f, id);
    let running = ask("run/running", json!({ "project": f.dir.path() }));
    assert_eq!(running, json!({ "running": [] }));
}

#[cfg(unix)]
#[test]
fn a_type_stands_in_for_another_where_both_run_a_line() {
    let f = fixture();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    let payload = |id: &str, instead: Value| json!({ "id": id, "title": "t", "impl": id, "schema": { "type": "object" }, "produces": true, "places": [".java"], "insteadOf": instead });
    for (id, instead) in [
        ("plain", json!([])),
        ("special", json!(["com.example.sample/plain"])),
    ] {
        f.types
            .add(type_def(&manifest, &payload(id, instead)).expect("type"));
    }
    f.executions
        .set_caller(|_plugin, implementation, method, _args, _timeout| {
            Ok(match (method, implementation) {
                ("places", "plain") => {
                    json!({ "places": [{ "line": 1, "name": "A" }, { "line": 7, "name": "A" }] })
                }
                ("places", _) => json!({ "places": [{ "line": 1, "name": "A" }] }),
                ("produce", _) => json!({ "name": "A", "options": { "by": implementation } }),
                _ => json!({ "command": "true" }),
            })
        });
    let file = f.dir.path().join("A.java");
    let places = f.executions.places(WINDOW, &file, "").expect("places");
    let told: Vec<(usize, &str)> = places.iter().map(|p| (p.line, p.kind.as_str())).collect();
    assert_eq!(
        told,
        [
            (1, "com.example.sample/special"),
            (7, "com.example.sample/plain")
        ]
    );
    let made = f.executions.produce(f.dir.path(), &file, "", 1, None);
    let made = made.expect("asked").expect("made");
    assert_eq!(made.options["by"], "special");
    // Neither says it is for makefiles, though both would answer.
    let other = f.dir.path().join("Makefile");
    let made = f.executions.produce(f.dir.path(), &other, "", 1, None);
    assert!(made.expect("asked").is_none());
}

#[cfg(unix)]
#[test]
fn a_configuration_runs_on_the_target_it_names() {
    let f = fixture();
    let root = f.dir.path().to_path_buf();
    let manifest = devforge_plugin_manifest::Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.sample\"\nname = \"n\"\nversion = \"1.0.0\"\n[compatibility]\nplatform = \">=0.1.0\"\n",
    )
    .expect("manifest");
    let payload = json!({ "id": "box", "title": "t", "impl": "box", "schema": {
        "type": "object", "required": ["host"], "properties": { "host": { "type": "string" } },
    } });
    let kind = crate::execution_targets::target_type(&manifest, &payload);
    f.types
        .add_target_type(kind.expect("valid").expect("for every system"));
    f.executions
        .set_caller(|_plugin, implementation, method, args, _timeout| {
            assert_eq!((implementation, method), ("box", "launch"));
            assert_eq!(args["target"]["options"]["host"], "a");
            let script = "\"$0\" \"$@\"; echo there";
            let launch = &args["launch"];
            let mut inner = vec![json!("-c"), json!(script), launch["command"].clone()];
            inner.extend(launch["args"].as_array().cloned().unwrap_or_default());
            Ok(
                json!({ "launch": { "command": "sh", "args": inner, "env": launch["env"] },
                       "cleanup": { "command": "touch", "args": ["cleaned"] } }),
            )
        });
    let target = |name: &str, options: Value| crate::execution_targets::Target {
        name: name.into(),
        kind: "com.example.sample/box".into(),
        options,
    };
    let host = json!({ "host": "a" });
    f.executions
        .save_target(&root, &target("Box", host.clone()), None)
        .expect("saved");
    let configuration = |name: &str, target: &str| Configuration {
        name: name.into(),
        kind: COMMAND_TYPE.into(),
        options: json!({ "program": "sh", "arguments": ["-c", "echo $A"], "environment": ["A=1"] }),
        target: Some(target.into()),
        ..Configuration::default()
    };
    save(&root, &configuration("One", "Box"), None).expect("saved");
    save(&root, &configuration("Lost", "Gone"), None).expect("saved");
    let run = |name: &str, mode: Mode| f.executions.start(WINDOW, name, mode, &[]);
    let id = run("One", Mode::Run).expect("runs")["id"]
        .as_u64()
        .expect("id");
    assert_eq!(finished(&f, id)["exitCode"], json!(0));
    assert_eq!(text(&f, id, "stdout"), "1\nthere\n");
    until("it is cleaned up", || root.join("cleaned").exists());

    let id = run("Lost", Mode::Run).expect("starts")["id"]
        .as_u64()
        .expect("id");
    assert_eq!(finished(&f, id)["error"]["code"], "run.target.unknown");
    let refused = run("One", Mode::Coverage).expect_err("only here");
    assert_eq!(refused.code(), "run.target.coverage");

    // Its configurations follow a target to its new name.
    f.executions
        .save_target(&root, &target("Case", json!({})), Some("Box"))
        .expect("renamed");
    let one = crate::run_configurations::find(&root, "One").expect("there");
    assert_eq!(one.target.as_deref(), Some("Case"));
    let id = run("One", Mode::Run).expect("starts")["id"]
        .as_u64()
        .expect("id");
    assert_eq!(finished(&f, id)["error"]["code"], "run.target.invalid");
}

#[cfg(unix)]
fn sh(f: &Fixture, name: &str, line: &str, before: &[&str], env_files: &[&str]) {
    let strings = |names: &[&str]| names.iter().map(ToString::to_string).collect();
    let configuration = Configuration {
        name: name.into(),
        kind: COMMAND_TYPE.into(),
        options: json!({ "program": "sh", "arguments": ["-c", line], "environment": ["OWN=mine"] }),
        before: strings(before),
        env_files: strings(env_files),
        ..Configuration::default()
    };
    save(f.dir.path(), &configuration, None).expect("save");
}

#[cfg(unix)]
fn named(f: &Fixture, name: &str) -> Option<Value> {
    f.executions
        .list(WINDOW)
        .into_iter()
        .find(|e| e["name"] == name)
}

#[cfg(unix)]
#[test]
fn what_a_run_needs_ends_well_before_it_starts() {
    let f = fixture();
    let made = f.dir.path().join("made");
    std::fs::write(f.dir.path().join(".env"), "OWN=file\nPORT=81\n").expect("write");
    sh(&f, "Make", "sleep 0.2; echo done > made", &[], &[]);
    sh(&f, "App", "cat made; echo $OWN $PORT", &["Make"], &[".env"]);
    let started = f
        .executions
        .start(WINDOW, "App", Mode::Run, &[])
        .expect("starts");
    let id = started["id"].as_u64().expect("id");
    until("it waits", || summary(&f, id)["waiting"] == "Make");
    assert!(!made.exists());
    until("it ends", || summary(&f, id)["state"] == "exited");
    assert_eq!(summary(&f, id)["waiting"], Value::Null);
    let output = f.executions.output(id).expect("output").to_string();
    assert!(output.contains("done"), "{output}");
    assert!(output.contains("mine 81"), "{output}");

    // One that fails keeps it from starting.
    sh(&f, "Make", "exit 3", &[], &[]);
    let id = f
        .executions
        .start(WINDOW, "App", Mode::Run, &[])
        .expect("starts")["id"]
        .as_u64()
        .expect("id");
    until("it fails", || summary(&f, id)["state"] == "failed");
    let ended = summary(&f, id);
    assert_eq!(ended["error"]["code"], "run.before.failed");
    assert_eq!(ended["error"]["params"]["name"], "Make");

    // Stopped while it waits, it takes what runs before it along.
    sh(&f, "Make", "sleep 30", &[], &[]);
    let id = f
        .executions
        .start(WINDOW, "App", Mode::Run, &[])
        .expect("starts")["id"]
        .as_u64()
        .expect("id");
    until("the first runs", || {
        named(&f, "Make").is_some_and(|e| e["state"] == "running")
    });
    f.executions.stop(id).expect("stops");
    until("both ended", || {
        summary(&f, id)["state"] == "exited"
            && named(&f, "Make").is_some_and(|e| e["state"] == "exited")
    });

    sh(&f, "App", "true", &[], &["gone.env"]);
    let id = f
        .executions
        .start(WINDOW, "App", Mode::Run, &[])
        .expect("starts")["id"]
        .as_u64()
        .expect("id");
    until("it fails", || summary(&f, id)["state"] == "failed");
    assert_eq!(summary(&f, id)["error"]["code"], "run.env-file.unreadable");
}

#[cfg(unix)]
#[test]
fn a_group_starts_its_configurations_together_or_none() {
    let f = fixture();
    sh(&f, "Api", "sleep 30", &[], &[]);
    sh(&f, "Web", "sleep 30", &[], &[]);
    let group = |members: Value| {
        let configuration = Configuration {
            name: "All".into(),
            kind: GROUP_TYPE.into(),
            options: json!({ "configurations": members }),
            ..Configuration::default()
        };
        save(f.dir.path(), &configuration, None).expect("save");
    };
    group(json!(["Api", "Gone"]));
    let start = || f.executions.start(WINDOW, "All", Mode::Run, &[]);
    assert_eq!(
        start().expect_err("one is gone").code(),
        "run.configuration.unknown"
    );
    assert!(f.executions.list(WINDOW).is_empty());
    group(json!(["Api", "Web"]));
    start().expect("starts");
    until("both run", || {
        ["Api", "Web"]
            .iter()
            .all(|name| named(&f, name).is_some_and(|e| e["state"] == "running"))
    });
    f.executions.stop_all();
}
