use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::{Key, Launch, Notes, PROTOCOL, Pool, Sidecar};

/// A service for the tests, loaded from its own jar as a plugin's would be.
const TEST_SERVICE: &str = r#"
package org.example.test;

import java.util.Map;
import org.devlive.devforge.bridge.BridgeException;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

public final class TestService implements BridgeService {
    @Override
    public String name() {
        return "test";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) throws Exception {
        switch (method) {
            case "echo":
                return params;
            case "fail":
                throw new BridgeException("test.failed").with("what", params.get("what"));
            case "crash":
                throw new IllegalStateException("boom");
            case "slow":
                while (!call.cancelled()) {
                    Thread.sleep(10);
                }
                return "stopped";
            case "progress":
                for (int i = 1; i <= 3; i++) {
                    call.notify("$/progress", Map.of("step", i));
                }
                return "done";
            case "print":
                System.out.println("printed to stdout");
                return "ok";
            case "wait":
                Thread.sleep(((Number) params.get("ms")).longValue());
                return params.get("ms");
            case "die":
                Runtime.getRuntime().halt(3);
                return null;
            default:
                throw new BridgeException("bridge.method-unknown").with("method", method);
        }
    }
}
"#;

/// A service whose name is taken: left out with a warning.
const CLASH: &str = r#"
package org.example.test;

import java.util.Map;
import org.devlive.devforge.bridge.BridgeService;
import org.devlive.devforge.bridge.Call;

public final class Clash implements BridgeService {
    @Override
    public String name() {
        return "bridge";
    }

    @Override
    public Object call(String method, Map<String, Object> params, Call call) {
        return "taken";
    }
}
"#;

struct Fixture {
    java: PathBuf,
    sidecar: PathBuf,
    service: PathBuf,
}

/// A JDK's tool: from `JAVA_HOME`, else the `PATH`'s.
fn tool(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    match std::env::var_os("JAVA_HOME") {
        Some(home) => Path::new(&home).join("bin").join(file),
        None => PathBuf::from(file),
    }
}

fn run(program: &Path, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .status()
        .is_ok_and(|status| status.success())
}

fn java_files(dir: &Path, out: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).expect("dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            java_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "java") {
            out.push(path.display().to_string());
        }
    }
}

/// Compiles `sources` into `jar` with `classpath`; `false` without a JDK 21 or later.
fn build_jar(
    dir: &Path,
    name: &str,
    sources: &[String],
    classpath: Option<&Path>,
    services: Option<&str>,
) -> Option<PathBuf> {
    let classes = dir.join(format!("{name}-classes"));
    std::fs::create_dir_all(&classes).expect("classes");
    let mut args = vec!["--release", "21", "-d"];
    let classes_text = classes.display().to_string();
    args.push(&classes_text);
    let cp_text = classpath.map(|p| p.display().to_string());
    if let Some(cp) = &cp_text {
        args.push("-cp");
        args.push(cp);
    }
    let refs: Vec<&str> = sources.iter().map(String::as_str).collect();
    args.extend(refs);
    if !run(&tool("javac"), &args) {
        return None;
    }
    if let Some(services) = services {
        let meta = classes.join("META-INF/services");
        std::fs::create_dir_all(&meta).expect("meta");
        std::fs::write(
            meta.join("org.devlive.devforge.bridge.BridgeService"),
            services,
        )
        .expect("services");
    }
    let jar = dir.join(format!("{name}.jar"));
    let jar_text = jar.display().to_string();
    run(
        &tool("jar"),
        &["--create", "--file", &jar_text, "-C", &classes_text, "."],
    )
    .then_some(jar)
}

/// The sidecar and the test service, built once; `None` without a JDK 21 or later.
fn fixture() -> Option<&'static Fixture> {
    static BUILT: OnceLock<Option<Fixture>> = OnceLock::new();
    BUILT
        .get_or_init(|| {
            let dir = std::env::temp_dir()
                .join(format!("devforge-jvm-bridge-test-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).expect("dir");
            let mut sources = Vec::new();
            java_files(
                &Path::new(env!("CARGO_MANIFEST_DIR")).join("../jvm/sidecar/src"),
                &mut sources,
            );
            let sidecar = build_jar(&dir, "sidecar", &sources, None, None)?;
            let test_dir = dir.join("test-src");
            std::fs::create_dir_all(&test_dir).expect("test src");
            std::fs::write(test_dir.join("TestService.java"), TEST_SERVICE).expect("source");
            std::fs::write(test_dir.join("Clash.java"), CLASH).expect("source");
            let test_sources = vec![
                test_dir.join("TestService.java").display().to_string(),
                test_dir.join("Clash.java").display().to_string(),
            ];
            let service = build_jar(
                &dir,
                "test-service",
                &test_sources,
                Some(&sidecar),
                Some("org.example.test.TestService\norg.example.test.Clash\n"),
            )?;
            Some(Fixture {
                java: tool("java"),
                sidecar,
                service,
            })
        })
        .as_ref()
}

macro_rules! fixture_or_skip {
    () => {
        match fixture() {
            Some(fixture) => fixture,
            None => {
                eprintln!("skipped: no JDK 21 or later to build the sidecar");
                return;
            }
        }
    };
}

fn launch(fixture: &Fixture) -> Launch {
    Launch {
        java: fixture.java.clone(),
        classpath: vec![fixture.sidecar.clone(), fixture.service.clone()],
        jvm_args: Vec::new(),
    }
}

type Heard = Arc<Mutex<Vec<(String, Value)>>>;

fn listener() -> (Notes, Heard) {
    let heard: Heard = Arc::default();
    let sink = Arc::clone(&heard);
    let notes: Notes = Arc::new(move |method: &str, params: &Value| {
        sink.lock()
            .expect("heard")
            .push((method.to_string(), params.clone()));
    });
    (notes, heard)
}

fn start(fixture: &Fixture) -> (Sidecar, Heard) {
    let (notes, heard) = listener();
    (
        Sidecar::start(&launch(fixture), notes).expect("started"),
        heard,
    )
}

const SECOND: Duration = Duration::from_secs(10);

#[test]
fn a_started_sidecar_names_its_runtime_and_services() {
    let fixture = fixture_or_skip!();
    let (sidecar, heard) = start(fixture);
    let info = sidecar.info().expect("info");
    assert_eq!(info.protocol, PROTOCOL);
    assert_eq!(
        info.services,
        ["bridge", "test"],
        "the clashing service is left out"
    );
    assert!(info.java_version.starts_with(|c: char| c.is_ascii_digit()));
    assert!(sidecar.alive());
    std::thread::sleep(Duration::from_millis(200));
    let warned = heard.lock().expect("heard").iter().any(|(method, params)| {
        method == "$/log" && params["text"].as_str().is_some_and(|t| t.contains("Clash"))
    });
    assert!(warned, "the left-out service is logged");
    sidecar.shutdown(SECOND);
    assert!(!sidecar.alive());
}

#[test]
fn calls_carry_json_both_ways_and_errors_keep_their_codes() {
    let fixture = fixture_or_skip!();
    let (sidecar, _) = start(fixture);
    let sent = json!({ "text": "中文 \"quoted\"\n\ttab", "n": 42, "f": 1.5, "list": [true, null, {"a": []}] });
    assert_eq!(
        sidecar
            .request("test/echo", sent.clone(), SECOND)
            .expect("echo"),
        sent
    );
    assert_eq!(
        sidecar
            .request("bridge/ping", json!({"x": 1}), SECOND)
            .expect("ping"),
        json!({"x": 1})
    );

    let failed = sidecar
        .request("test/fail", json!({ "what": "pom" }), SECOND)
        .expect_err("fail");
    assert_eq!(failed.code(), "test.failed");
    assert_eq!(
        failed.params().get("what"),
        Some(&devforge_base::ParamValue::Text("pom".into()))
    );
    let crashed = sidecar
        .request("test/crash", json!({}), SECOND)
        .expect_err("crash");
    assert_eq!(crashed.code(), "bridge.failed");
    for method in ["test/nothing", "nobody/here", "noslash"] {
        let unknown = sidecar
            .request(method, json!({}), SECOND)
            .expect_err("unknown");
        assert_eq!(unknown.code(), "bridge.method-unknown", "{method}");
    }
    let invalid = sidecar
        .request("test/echo", json!([1]), SECOND)
        .expect_err("params");
    assert_eq!(invalid.code(), "bridge.params-invalid");

    assert_eq!(
        sidecar
            .request("test/print", json!({}), SECOND)
            .expect("print"),
        "ok"
    );
    assert_eq!(
        sidecar
            .request("test/echo", json!({"after": "print"}), SECOND)
            .expect("still fine"),
        json!({"after": "print"}),
        "printing to System.out does not break the channel"
    );
    sidecar.shutdown(SECOND);
}

#[test]
fn a_service_tells_the_plugin_about_a_call() {
    let fixture = fixture_or_skip!();
    let (sidecar, heard) = start(fixture);
    assert_eq!(
        sidecar
            .request("test/progress", json!({}), SECOND)
            .expect("done"),
        "done"
    );
    let steps: Vec<Value> = heard
        .lock()
        .expect("heard")
        .iter()
        .filter(|(method, _)| method == "$/progress")
        .map(|(_, params)| params["data"]["step"].clone())
        .collect();
    assert_eq!(steps, [json!(1), json!(2), json!(3)]);

    // With a listener, the notes of that call go to it, as their data, and nowhere else.
    heard.lock().expect("heard").clear();
    let (own, told) = listener();
    let done = sidecar
        .call_with("test/progress", json!({}), SECOND, &|| false, Some(own))
        .expect("done");
    assert_eq!(done, "done");
    let steps: Vec<Value> = told
        .lock()
        .expect("told")
        .iter()
        .filter(|(method, _)| method == "$/progress")
        .map(|(_, data)| data["step"].clone())
        .collect();
    assert_eq!(steps, [json!(1), json!(2), json!(3)]);
    let elsewhere = heard
        .lock()
        .expect("heard")
        .iter()
        .any(|(m, _)| m == "$/progress");
    assert!(
        !elsewhere,
        "the notes of a call with a listener stay with it"
    );
    sidecar.shutdown(SECOND);
}

#[test]
fn calls_run_side_by_side_and_can_be_cancelled_or_time_out() {
    let fixture = fixture_or_skip!();
    let (sidecar, _) = start(fixture);
    let sidecar = Arc::new(sidecar);
    let slow = {
        let sidecar = Arc::clone(&sidecar);
        std::thread::spawn(move || sidecar.request("test/wait", json!({ "ms": 800 }), SECOND))
    };
    std::thread::sleep(Duration::from_millis(100));
    assert!(sidecar.busy());
    let started = Instant::now();
    sidecar
        .request("bridge/ping", json!({}), SECOND)
        .expect("ping");
    assert!(
        started.elapsed() < Duration::from_millis(500),
        "not behind the slow call"
    );
    assert_eq!(slow.join().expect("thread").expect("waited"), json!(800));

    let stop = AtomicBool::new(false);
    let cancelling = std::thread::scope(|scope| {
        scope.spawn(|| {
            std::thread::sleep(Duration::from_millis(200));
            stop.store(true, Ordering::SeqCst);
        });
        sidecar.call("test/slow", json!({}), SECOND, &|| {
            stop.load(Ordering::SeqCst)
        })
    });
    assert!(cancelling.expect_err("cancelled").is_cancelled());

    let late = sidecar.request(
        "test/wait",
        json!({ "ms": 2000 }),
        Duration::from_millis(200),
    );
    assert_eq!(late.expect_err("timeout").code(), "bridge.sidecar-timeout");
    assert!(!sidecar.busy(), "nothing left waiting");
    sidecar
        .request("bridge/ping", json!({}), SECOND)
        .expect("still serving");
    sidecar.shutdown(SECOND);
}

#[test]
fn a_sidecar_that_dies_fails_its_calls() {
    let fixture = fixture_or_skip!();
    let (sidecar, _) = start(fixture);
    let error = sidecar
        .request("test/die", json!({}), SECOND)
        .expect_err("died");
    assert_eq!(error.code(), "bridge.sidecar-exited");
    std::thread::sleep(Duration::from_millis(100));
    assert!(!sidecar.alive());
    let after = sidecar
        .request("bridge/ping", json!({}), SECOND)
        .expect_err("gone");
    assert_eq!(after.code(), "bridge.sidecar-exited");
}

#[test]
fn a_missing_java_does_not_start() {
    let (notes, _) = listener();
    let error = Sidecar::start(
        &Launch {
            java: PathBuf::from("/nowhere/bin/java"),
            classpath: Vec::new(),
            jvm_args: Vec::new(),
        },
        notes,
    )
    .expect_err("no java");
    assert_eq!(error.code(), "bridge.sidecar-start");
}

#[test]
fn the_pool_reuses_sidecars_and_stops_idle_or_dead_ones() {
    let fixture = fixture_or_skip!();
    let (notes, _) = listener();
    let pool = Pool::new(Duration::from_millis(300), notes);
    let key = Key {
        purpose: "test".into(),
        java: fixture.java.clone(),
        classpath: Vec::new(),
        jvm_args: Vec::new(),
    };
    let first = pool.get(&key, || Ok(launch(fixture))).expect("first");
    let again = pool
        .get(&key, || panic!("not started again"))
        .expect("again");
    assert!(Arc::ptr_eq(&first, &again));
    let other = Key {
        purpose: "other".into(),
        ..key.clone()
    };
    pool.get(&other, || Ok(launch(fixture))).expect("other");
    assert_eq!(pool.len(), 2);
    // Starting the second JVM may take longer than the idle time.
    first
        .request("bridge/ping", json!({}), SECOND)
        .expect("used");
    assert_eq!(pool.reap(), 0, "not idle yet");

    std::thread::sleep(Duration::from_millis(350));
    first
        .request("bridge/ping", json!({}), SECOND)
        .expect("used");
    assert_eq!(pool.reap(), 1, "only the idle one goes");
    assert_eq!(pool.len(), 1);

    let _ = first.request("test/die", json!({}), SECOND);
    std::thread::sleep(Duration::from_millis(100));
    let pid = first.info().expect("info").pid;
    let restarted = pool.get(&key, || Ok(launch(fixture))).expect("restarted");
    assert_ne!(
        restarted.info().expect("info").pid,
        pid,
        "a dead sidecar is replaced"
    );
    pool.shutdown();
    assert!(pool.is_empty());
    assert!(!restarted.alive());
}
