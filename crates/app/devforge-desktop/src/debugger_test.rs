use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use devforge_dap_bridge::State;
use devforge_plugin_manifest::Manifest;
use devforge_store::Store;
use serde_json::{Value, json};

use super::{AdapterLaunch, DebugAdapters, Debugger, UserBreakpoint, adapter_def};
use crate::executions::Executions;
use crate::projects::Shell;
use crate::run_configurations::{Configuration, RunTypes, save, type_def};
use crate::sessions::Windows;
use crate::testing::{FakeShell, fake_debug_adapter};

const WINDOW: &str = "project-1";

fn manifest(process: &str) -> Manifest {
    Manifest::parse(&format!(
        r#"schema = 1
[plugin]
id = "com.example.sample"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
[permissions]
process = [{process}]
"#
    ))
    .expect("manifest")
}

#[test]
fn declarations_are_checked() {
    let at = Path::new("/plugins/sample");
    let granted = manifest(r#""@plugin:bin/{target}/adapter{exe}""#);
    let def = adapter_def(
        &granted,
        at,
        &json!({ "id": "a", "type": "sample", "command": "bin/{target}/adapter{exe}", "args": ["-v"] }),
    )
    .expect("program");
    assert_eq!(def.kind, "sample");
    assert!(matches!(def.launch, AdapterLaunch::Program { ref args, .. } if args == &["-v"]));
    let plain = manifest("");
    let code = adapter_def(
        &plain,
        at,
        &json!({ "id": "a", "type": "sample", "impl": "x" }),
    )
    .expect("code");
    assert_eq!(
        code.launch,
        AdapterLaunch::Code {
            implementation: "x".into()
        }
    );
    let refused = adapter_def(
        &plain,
        at,
        &json!({ "id": "a", "type": "sample", "command": "bin/{target}/adapter{exe}" }),
    );
    assert_eq!(
        refused.expect_err("not permitted").code(),
        "plugin.debug-adapter.not-permitted"
    );
    for bad in [
        json!({ "id": "a", "type": "", "impl": "x" }),
        json!({ "id": "a", "type": "t", "impl": "x", "command": "c" }),
        json!({ "id": "a", "type": "t" }),
        json!({ "id": "a", "type": "t", "impl": "x", "extra": 1 }),
    ] {
        assert_eq!(
            adapter_def(&granted, at, &bad).expect_err("bad").code(),
            "plugin.contribution.invalid"
        );
    }
    let adapters = DebugAdapters::default();
    adapters.add(code);
    assert!(adapters.for_kind("sample").is_some());
    adapters.remove_plugin(plain.id());
    assert!(adapters.for_kind("sample").is_none());
}

struct Fixture {
    dir: tempfile::TempDir,
    executions: Arc<Executions>,
    debugger: Arc<Debugger>,
    types: Arc<RunTypes>,
    adapters: Arc<DebugAdapters>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert(WINDOW.into(), dir.path().to_path_buf());
    let windows = Arc::new(Windows::default());
    let types = Arc::new(RunTypes::default());
    let executions = Executions::new(
        Arc::clone(&types),
        Arc::clone(&shell) as Arc<dyn Shell>,
        Arc::clone(&windows),
    );
    let adapters = Arc::new(DebugAdapters::default());
    let debugger = Debugger::new(
        Arc::clone(&adapters),
        Arc::new(Store::in_memory().expect("store")),
        shell as Arc<dyn Shell>,
        windows,
    )
    .expect("debugger");
    executions.set_debugger(Arc::clone(&debugger));
    Fixture {
        dir,
        executions,
        debugger,
        types,
        adapters,
    }
}

fn at(line: u32) -> UserBreakpoint {
    UserBreakpoint {
        line,
        condition: None,
        log_message: None,
        enabled: true,
    }
}

#[test]
fn breakpoints_are_kept_per_project_and_file() {
    let f = fixture();
    let root = f.dir.path();
    let disabled = UserBreakpoint {
        enabled: false,
        condition: Some("x > 1".into()),
        ..at(2)
    };
    f.debugger
        .set_breakpoints(root, "/p/A.java", &[at(9), disabled.clone(), at(9)])
        .expect("set");
    f.debugger
        .set_breakpoints(root, "/p/B.java", &[at(1)])
        .expect("set");
    let files = f.debugger.breakpoints(root).expect("list");
    assert_eq!(files["/p/A.java"], vec![disabled, at(9)]);
    assert!(
        f.debugger
            .breakpoints(Path::new("/other"))
            .expect("other")
            .is_empty()
    );
    f.debugger
        .set_breakpoints(root, "/p/B.java", &[])
        .expect("clear");
    let files = f.debugger.breakpoints(root).expect("list");
    assert_eq!(files.keys().collect::<Vec<_>>(), ["/p/A.java"]);
    // A breakpoint the page sends without `enabled` is enabled.
    let parsed: UserBreakpoint = serde_json::from_value(json!({ "line": 3 })).expect("parse");
    assert!(parsed.enabled);
}

fn until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting until {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A plugin type `com.example.sample/app` debugged by the test adapter, whose code answers
/// `debug` with `answer` (and the program file's path as `program`).
fn debuggable(f: &Fixture, program: &Path, answer: Value) {
    let manifest = manifest("");
    f.types.add(
        type_def(
            &manifest,
            &json!({ "id": "app", "title": "t", "impl": "runner", "debugger": "fake",
                     "schema": { "type": "object" } }),
        )
        .expect("type"),
    );
    f.adapters.add(
        adapter_def(
            &manifest,
            Path::new("/p"),
            &json!({ "id": "a", "type": "fake", "impl": "adapter" }),
        )
        .expect("adapter"),
    );
    let program = program.to_path_buf();
    let caller = move |_: &devforge_base::PluginId,
                       implementation: &str,
                       method: &str,
                       _: &Value| match (implementation, method) {
        ("adapter", "adapter") => Ok(json!({ "command": fake_debug_adapter() })),
        ("runner", "debug") => {
            let mut answer = answer.clone();
            answer["arguments"]["program"] = json!(program);
            Ok(answer)
        }
        other => panic!("unexpected call {other:?}"),
    };
    f.debugger.set_caller(caller.clone());
    f.executions
        .set_caller(move |plugin, implementation, method, args, _timeout| {
            caller(plugin, implementation, method, args)
        });
    let configuration = Configuration {
        name: "App".into(),
        kind: "com.example.sample/app".into(),
        options: json!({}),
    };
    save(f.dir.path(), &configuration, None).expect("save");
}

fn program(dir: &Path) -> PathBuf {
    let path = dir.join("program.txt");
    std::fs::write(&path, "one\ntwo\nthree\n").expect("write");
    path
}

fn summary(f: &Fixture, id: u64) -> Value {
    f.executions
        .list(WINDOW)
        .into_iter()
        .find(|e| e["id"] == json!(id))
        .expect("execution")
}

fn console(f: &Fixture, id: u64) -> String {
    f.executions.output(id).expect("output")["chunks"]
        .as_array()
        .expect("chunks")
        .iter()
        .map(|c| c["text"].as_str().unwrap_or_default())
        .collect()
}

#[test]
fn a_configuration_is_debugged_through_its_adapter() {
    let f = fixture();
    let path = program(f.dir.path());
    debuggable(&f, &path, json!({ "request": "launch", "arguments": {} }));
    f.debugger
        .set_breakpoints(f.dir.path(), &path.display().to_string(), &[at(2)])
        .expect("breakpoint");
    let started = f.executions.start(WINDOW, "App", true, &[]).expect("start");
    assert_eq!(started["debug"], json!(true));
    let id = started["id"].as_u64().expect("id");
    until("it stops at the breakpoint", || {
        f.debugger
            .session(id)
            .is_ok_and(|s| s.state() == State::Stopped)
    });
    assert_eq!(summary(&f, id)["state"], json!("running"));
    let session = f.debugger.session(id).expect("session");
    assert_eq!(session.stack(1, 1).expect("stack")[0].line, 2);
    let listing = f.debugger.listing(WINDOW).expect("listing");
    assert_eq!(
        listing["files"][0]["breakpoints"][0]["verified"],
        json!(true)
    );

    // A breakpoint set now reaches the session.
    f.debugger
        .set_breakpoints(f.dir.path(), &path.display().to_string(), &[at(2), at(3)])
        .expect("more");
    until("the adapter has it", || {
        session
            .breakpoints()
            .get(&path)
            .is_some_and(|b| b.len() == 2)
    });
    session.resume(1).expect("resume");
    until("it stops again", || {
        session.stopped().is_some() && session.stack(1, 1).is_ok_and(|s| s[0].line == 3)
    });
    session.resume(1).expect("resume");
    until("it ends", || summary(&f, id)["state"] == json!("exited"));
    assert_eq!(summary(&f, id)["exitCode"], json!(0));
    assert!(console(&f, id).contains("done"));
    assert_eq!(
        f.debugger.session(id).expect_err("gone").code(),
        "debug.session.unknown"
    );
}

#[cfg(unix)]
#[test]
fn a_program_of_its_own_is_started_and_waited_for() {
    let f = fixture();
    let path = program(f.dir.path());
    debuggable(
        &f,
        &path,
        json!({
            "request": "launch",
            "arguments": { "stopOnEntry": true },
            "launch": { "command": "sh", "args": ["-c", "echo listening; sleep 30"] },
            "waitFor": "listening",
        }),
    );
    let id = f.executions.start(WINDOW, "App", true, &[]).expect("start")["id"]
        .as_u64()
        .expect("id");
    until("it stops on entry", || {
        f.debugger
            .session(id)
            .is_ok_and(|s| s.stopped().is_some_and(|s| s.reason == "entry"))
    });
    assert!(console(&f, id).contains("listening"));
    f.executions.stop(id).expect("stop");
    until("the program ends", || {
        summary(&f, id)["state"] == json!("exited")
    });
    until("the session ends", || f.debugger.session(id).is_err());
}

#[test]
fn types_without_a_debugger_are_not_debugged() {
    let f = fixture();
    let configuration = Configuration {
        name: "Cmd".into(),
        kind: crate::run_configurations::COMMAND_TYPE.into(),
        options: json!({ "program": "true" }),
    };
    save(f.dir.path(), &configuration, None).expect("save");
    assert_eq!(
        f.executions
            .start(WINDOW, "Cmd", true, &[])
            .expect_err("no debugger")
            .code(),
        "run.debug.unsupported"
    );
}
