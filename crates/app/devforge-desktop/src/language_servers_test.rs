use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use devforge_base::PluginId;
use devforge_plugin_manifest::Manifest;
use serde_json::{Value, json};

use super::*;
use crate::documents::Change as DocumentChange;
use crate::testing::{FakeShell, fake_language_server};

const WINDOW: &str = "main";

struct Fixture {
    dir: tempfile::TempDir,
    documents: Arc<Documents>,
    decorations: Arc<Decorations>,
    servers: Arc<LanguageServers>,
    settings: Arc<crate::settings::SettingsService>,
}

fn def() -> ServerDef {
    ServerDef {
        plugin: PluginId::parse("com.example.sample").expect("id"),
        id: "fake".into(),
        language_id: "plaintext".into(),
        language_ids: BTreeMap::from([(".x.txt".into(), "fancy".into())]),
        extensions: vec![".txt".into()],
        filenames: vec!["NOTES".into()],
        launch: Launch::Program {
            program: fake_language_server().to_path_buf(),
            args: Vec::new(),
        },
        initialization_options: json!({}),
        plugin_name: "plugin.name".into(),
        logs: Vec::new(),
        shown_as: BTreeMap::new(),
    }
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().expect("temp");
    let shell = Arc::new(FakeShell::default());
    shell
        .projects
        .lock()
        .expect("projects")
        .insert(WINDOW.into(), dir.path().to_path_buf());
    let documents = Arc::new(Documents::new().expect("documents"));
    let decorations = Arc::new(Decorations::new());
    let servers = LanguageServers::new(
        Arc::clone(&documents),
        Arc::clone(&decorations),
        Arc::clone(&shell) as Arc<dyn Shell>,
    );
    servers.follow(&documents);
    servers.add(def());
    let platform = PluginId::parse(crate::i18n::PLATFORM).expect("id");
    let settings =
        Arc::new(crate::settings::SettingsService::new(&platform, None).expect("settings"));
    servers.set_settings(Arc::clone(&settings));
    Fixture {
        dir,
        documents,
        decorations,
        servers,
        settings,
    }
}

/// Waits up to ten seconds for `check` to hold.
fn until(what: &str, mut check: impl FnMut() -> bool) {
    let start = Instant::now();
    while !check() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn ready(servers: &LanguageServers, id: DocumentId) -> Arc<Running> {
    until("the server started and opened the document", || {
        servers
            .running()
            .iter()
            .any(|r| lock(&r.documents).contains_key(&id))
    });
    servers.running().remove(0)
}

fn server_text(running: &Running, path: &Path) -> Value {
    running
        .server
        .request(
            "fake/text",
            json!({ "uri": file_uri(path) }),
            Duration::from_secs(5),
        )
        .expect("text")
}

#[test]
fn a_document_opened_in_a_project_window_reaches_its_server() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "hello TODO\n").expect("write");
    let other = f.dir.path().join("b.rs");
    std::fs::write(&other, "fn main() {}\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    f.documents.open(WINDOW, &other).expect("open other");
    let running = ready(&f.servers, info.id);
    assert_eq!(
        f.servers.running().len(),
        1,
        "one server per project and declaration"
    );
    assert_eq!(lock(&running.documents).len(), 1, "it takes only its files");
    assert_eq!(server_text(&running, &file), json!("hello TODO\n"));

    // Its problems become the document's layer, in UTF-16 offsets.
    until("problems arrived", || {
        f.decorations
            .get(info.id)
            .iter()
            .any(|l| l.layer == "lsp:com.example.sample/fake" && !l.diagnostics.is_empty())
    });
    let layer = f.decorations.get(info.id).remove(0);
    assert_eq!(layer.diagnostics[0].from, 6);
    assert_eq!(layer.diagnostics[0].to, 10);
    assert_eq!(layer.diagnostics[0].severity, Severity::Warning);

    // Edits follow it by ranges.
    let version = f
        .documents
        .edit(
            "editor",
            info.id,
            info.version,
            &[DocumentChange {
                from: 0,
                to: 5,
                insert: "bye".into(),
            }],
            None,
        )
        .expect("edit");
    assert_eq!(server_text(&running, &file), json!("bye TODO\n"));
    until("problems moved", || {
        f.decorations.get(info.id).first().is_some_and(|l| {
            l.version == version && l.diagnostics.first().is_some_and(|d| d.from == 4)
        })
    });

    let info_now = f.servers.info(info.id);
    assert_eq!(info_now["completion"], json!(true));
    assert_eq!(info_now["hover"], json!(true));
    let found = f
        .servers
        .completion(info.id, version, 2, None)
        .expect("completion");
    let labels: Vec<&str> = found.items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["alpha", "beta"]);
    let hover = f.servers.hover(info.id, version, 5).expect("hover");
    assert!(
        hover["markdown"]
            .as_str()
            .unwrap_or_default()
            .contains("TODO"),
        "{hover}"
    );
    let outdated = f
        .servers
        .completion(info.id, info.version, 2, None)
        .expect_err("outdated");
    assert_eq!(outdated.code(), "language.outdated");

    // Closing it tells the server; the last window of the project stops it.
    f.documents.close(WINDOW, info.id).expect("close");
    assert_eq!(server_text(&running, &file), Value::Null);
    f.servers.window_closed(WINDOW);
    assert!(f.servers.running().is_empty());
    until("the server stopped", || !running.server.is_running());
}

/// A server that tells problems only when asked, as the fixture does with `pull`.
#[test]
fn problems_are_asked_for_when_a_server_does_not_publish_them() {
    let f = fixture();
    let mut pulling = def();
    pulling.id = "pulling".into();
    pulling.extensions = vec![".pull".into()];
    pulling.language_ids = BTreeMap::from([(".two.pull".into(), "two".into())]);
    pulling.initialization_options = json!({ "pull": true });
    f.servers.add(pulling);
    let (one, two) = (f.dir.path().join("a.pull"), f.dir.path().join("b.two.pull"));
    std::fs::write(&one, "a TODO\n").expect("write");
    std::fs::write(&two, "TODO b\n").expect("write");
    let first = f.documents.open(WINDOW, &one).expect("open");
    let second = f.documents.open(WINDOW, &two).expect("open");
    let starts = |id| {
        f.decorations
            .get(id)
            .first()
            .and_then(|l| l.diagnostics.first().map(|d| d.from))
    };
    until("the problems of both files arrived", || {
        starts(first.id) == Some(2) && starts(second.id) == Some(0)
    });
    f.documents
        .edit(
            "editor",
            first.id,
            first.version,
            &[DocumentChange {
                from: 0,
                to: 2,
                insert: String::new(),
            }],
            None,
        )
        .expect("edit");
    until("the problem moved with the change", || {
        starts(first.id) == Some(0)
    });

    // Each file is opened as what it is.
    let running = ready(&f.servers, second.id);
    let language = |path: &Path| {
        running
            .server
            .request(
                "fake/language",
                json!({ "uri": file_uri(path) }),
                Duration::from_secs(5),
            )
            .expect("language")
    };
    assert_eq!(language(&one), json!("plaintext"));
    assert_eq!(language(&two), json!("two"));
}

#[test]
fn a_document_outside_any_project_window_starts_nothing() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("write");
    let info = f.documents.open("elsewhere", &file).expect("open");
    std::thread::sleep(Duration::from_millis(100));
    assert!(f.servers.running().is_empty());
    assert_eq!(f.servers.info(info.id)["servers"], json!([]));
    let none = f
        .servers
        .completion(info.id, info.version, 0, None)
        .expect("nothing");
    assert!(none.items.is_empty());
}

#[test]
fn a_server_that_cannot_start_is_given_up() {
    let f = fixture();
    f.servers.remove_plugin(&def().plugin);
    f.servers.add(ServerDef {
        launch: Launch::Program {
            program: f.dir.path().join("missing"),
            args: Vec::new(),
        },
        ..def()
    });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("write");
    for _ in 0..MAX_FAILURES + 1 {
        let info = f.documents.open(WINDOW, &file).expect("open");
        until("the start failed", || {
            lock(&f.servers.state).servers.is_empty()
        });
        f.documents.close(WINDOW, info.id).expect("close");
    }
    let key = (f.dir.path().to_path_buf(), def().plugin, "fake".to_string());
    assert_eq!(
        lock(&f.servers.state).failures.get(&key),
        Some(&MAX_FAILURES)
    );
}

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
    let manifest = manifest(r#""@plugin:bin/{target}/server{exe}""#);
    let def = server_def(
        &manifest,
        at,
        &json!({"id": "s", "languageId": "sample", "extensions": [".s"],
                "command": "bin/{target}/server{exe}", "args": ["--stdio"]}),
    )
    .expect("def");
    let Launch::Program { program, args } = &def.launch else {
        panic!("a program")
    };
    assert!(program.starts_with(at));
    assert_eq!(args, &["--stdio"]);
    assert!(def.takes(Path::new("/p/A.S")));
    assert!(!def.takes(Path::new("/p/.s")));

    let code = server_def(
        &manifest,
        at,
        &json!({"id": "s", "languageId": "sample", "filenames": ["x"], "impl": "server"}),
    )
    .expect("code");
    assert_eq!(
        code.launch,
        Launch::Code {
            implementation: "server".into()
        }
    );
    for (payload, code) in [
        (
            json!({"id": "s", "languageId": "sample", "extensions": [".s"], "command": "bin/other"}),
            "plugin.language-server.not-permitted",
        ),
        (
            json!({"id": "s", "languageId": "sample", "command": "bin/{target}/server{exe}"}),
            "plugin.contribution.invalid",
        ),
        (
            json!({"id": "s", "languageId": "sample", "extensions": [".s"]}),
            "plugin.contribution.invalid",
        ),
        (
            json!({"id": "s", "languageId": "sample", "extensions": [".s"], "impl": "x", "args": ["a"]}),
            "plugin.contribution.invalid",
        ),
        (
            json!({"id": "", "languageId": "sample", "extensions": [".s"], "impl": "x"}),
            "plugin.contribution.invalid",
        ),
    ] {
        let error = server_def(&manifest, at, &payload).expect_err("refused");
        assert_eq!(error.code(), code, "{payload}");
    }
}

#[test]
fn what_plugin_code_answers_is_checked() {
    let dir = tempfile::tempdir().expect("project");
    let root = dir.path();
    let program = root.join("server");
    let launched = launch_answer(
        &def(),
        root,
        &json!({"command": &program, "env": {"B": "2", "A": "1"},
                "initializationOptions": {"x": 1}, "settings": {"a": {"b": 2}}}),
    )
    .expect("launch");
    let Start::Now(launched) = launched else {
        panic!("a command");
    };
    assert_eq!(launched.command.program, program);
    assert_eq!(launched.command.cwd, root);
    assert_eq!(
        launched.command.env,
        [("A".into(), "1".into()), ("B".into(), "2".into())]
    );
    assert_eq!(launched.initialization_options, json!({"x": 1}));
    assert_eq!(section(&launched.settings, Some("a.b")), json!(2));
    assert_eq!(section(&launched.settings, Some("a.c")), Value::Null);
    assert_eq!(section(&launched.settings, None), launched.settings);
    let waiting = launch_answer(&def(), root, &json!({"waiting": true})).expect("waiting");
    assert_eq!(waiting, Start::Later);
    let missing = launch_answer(&def(), root, &json!({"missing": "missing.server"}));
    assert_eq!(
        missing.expect("missing"),
        Start::Missing(Lack {
            message: "missing.server".into(),
            action: None,
        })
    );
    let relative =
        launch_answer(&def(), root, &json!({"command": "server"})).expect_err("relative");
    assert_eq!(relative.code(), "language.launch-invalid");
}

#[test]
fn a_plugin_starts_and_configures_its_server_when_it_can() {
    let f = fixture();
    let plugin = def().plugin;
    f.servers.remove_plugin(&plugin);
    f.servers.add(ServerDef {
        launch: Launch::Code {
            implementation: "server".into(),
        },
        ..def()
    });
    let asked = Arc::new(Mutex::new(0));
    let count = Arc::clone(&asked);
    f.servers
        .set_caller(move |_plugin, implementation, method, args| {
            assert_eq!((implementation, method), ("server", LAUNCH));
            assert_eq!(args["server"], json!("fake"));
            let mut asked = count.lock().expect("asked");
            *asked += 1;
            if *asked == 1 {
                return Ok(json!({ "missing": "missing.server" }));
            }
            Ok(json!({
                "command": fake_language_server(),
                "settings": { "fake": { "x": 1 } },
            }))
        });
    let told: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let heard = Arc::clone(&told);
    f.servers.set_missing(move |_, _, text| {
        heard
            .lock()
            .expect("told")
            .push(text.map(|lack| lack.message.clone()));
    });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    until("the server waits", || {
        !lock(&f.servers.state).parked.is_empty()
    });
    assert!(f.servers.running().is_empty());
    let absent = f.servers.info(info.id)["absent"].clone();
    assert_eq!(absent[0]["plugin"], json!(plugin.as_str()));
    assert_eq!(absent[0]["state"], "waiting");
    assert_eq!(
        absent[0]["without"].as_array().map(Vec::len),
        Some(SOUGHT.len())
    );

    let project = json!(f.dir.path());
    let ask = |method: &str, server: &str| {
        f.servers.plugin_request(
            &plugin,
            method,
            json!({ "project": project, "server": server, "settings": { "fake": { "x": 2 } } }),
        )
    };
    let unknown = ask("language/start", "other").expect_err("unknown");
    assert_eq!(unknown.code(), "language.server-unknown");
    assert_eq!(
        ask("language/start", "fake").expect("start"),
        json!({ "started": true })
    );
    let running = ready(&f.servers, info.id);
    let expected = [Some("missing.server".to_string()), None];
    assert_eq!(*told.lock().expect("told"), expected);
    assert_eq!(f.servers.info(info.id)["absent"], json!([]));
    // The server asks for its configuration after `initialized`; the answer may still be on
    // its way.
    until("the server has its configuration", || {
        running
            .server
            .request("fake/config", json!({}), Duration::from_secs(5))
            .expect("config")
            == json!([{ "x": 1 }, null])
    });
    assert_eq!(
        ask("language/configure", "fake").expect("configure"),
        json!({ "running": true })
    );
    assert_eq!(
        ask("language/start", "fake").expect("again"),
        json!({ "started": false })
    );
}

#[test]
fn a_plugin_runs_a_command_of_its_server_starting_it_first() {
    let f = fixture();
    let plugin = def().plugin;
    f.servers.remove_plugin(&plugin);
    f.servers.add(ServerDef {
        launch: Launch::Code {
            implementation: "server".into(),
        },
        ..def()
    });
    f.servers
        .set_caller(|_plugin, _implementation, _method, _args| {
            Ok(json!({ "command": fake_language_server() }))
        });
    let execute = |server: &str| {
        f.servers.plugin_request(
            &plugin,
            "language/execute",
            json!({ "project": f.dir.path(), "server": server,
                    "command": "sample.run", "arguments": [1, "a"] }),
        )
    };
    // No window opened a file of it yet.
    assert_eq!(
        execute("fake").expect("execute"),
        json!({ "command": "sample.run", "arguments": [1, "a"] })
    );
    assert_eq!(f.servers.running().len(), 1);
    assert_eq!(
        execute("other").expect_err("unknown").code(),
        "language.server-unknown"
    );
}

#[test]
fn a_command_of_a_server_that_does_not_start_fails() {
    let f = fixture();
    let plugin = def().plugin;
    f.servers.remove_plugin(&plugin);
    f.servers.add(ServerDef {
        launch: Launch::Code {
            implementation: "server".into(),
        },
        ..def()
    });
    f.servers
        .set_caller(|_plugin, _implementation, _method, _args| {
            Err(devforge_base::Error::new("sample.broken"))
        });
    let failed = f
        .servers
        .plugin_request(
            &plugin,
            "language/execute",
            json!({ "project": f.dir.path(), "server": "fake", "command": "sample.run" }),
        )
        .expect_err("failed");
    assert_eq!(failed.code(), "language.server-failed");
}

#[test]
fn the_windows_of_the_project_hear_that_a_server_did_not_start() {
    use devforge_protocol::{Frame, Message, decode, in_proc_pair};

    let f = fixture();
    let windows: Arc<crate::sessions::Windows> = Arc::default();
    let (page, core) = in_proc_pair();
    windows.register(WINDOW, core);
    f.servers.set_windows(windows);
    let plugin = def().plugin;
    f.servers.remove_plugin(&plugin);
    f.servers.add(ServerDef {
        launch: Launch::Code {
            implementation: "server".into(),
        },
        ..def()
    });
    f.servers
        .set_caller(|_plugin, _implementation, _method, _args| {
            Err(devforge_base::Error::new("sample.broken").with("why", "old"))
        });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("write");
    f.documents.open(WINDOW, &file).expect("open");
    let told = loop {
        match page.recv_frame(Some(Duration::from_secs(10))) {
            Ok(Some(Frame::Text(text))) => {
                if let Message::Notification { method, params } = decode(&text).expect("decode")
                    && method == super::FAILED
                {
                    break params;
                }
            }
            other => panic!("not told: {other:?}"),
        }
    };
    assert_eq!(told["plugin"], json!(plugin.as_str()));
    assert_eq!(told["server"], json!("fake"));
    assert_eq!(told["error"]["code"], json!("sample.broken"));
    assert_eq!(told["error"]["params"]["why"], json!("old"));
}

#[test]
fn a_server_that_gave_up_starts_again_when_its_plugin_asks() {
    let f = fixture();
    let plugin = def().plugin;
    f.servers.remove_plugin(&plugin);
    f.servers.add(ServerDef {
        launch: Launch::Code {
            implementation: "server".into(),
        },
        ..def()
    });
    let fixed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let ready_now = Arc::clone(&fixed);
    f.servers
        .set_caller(move |_plugin, _implementation, _method, _args| {
            if ready_now.load(std::sync::atomic::Ordering::SeqCst) {
                Ok(json!({ "command": fake_language_server() }))
            } else {
                Err(devforge_base::Error::new("sample.broken"))
            }
        });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    until("the start failed", || {
        lock(&f.servers.state).failures.values().any(|n| *n > 0)
    });
    fixed.store(true, std::sync::atomic::Ordering::SeqCst);
    let asked = f
        .servers
        .plugin_request(
            &plugin,
            "language/start",
            json!({ "project": f.dir.path(), "server": "fake" }),
        )
        .expect("start");
    assert_eq!(asked, json!({ "started": true }));
    // The open document reaches the server that now runs.
    ready(&f.servers, info.id);
    assert!(lock(&f.servers.state).failures.is_empty());
}

#[test]
fn capabilities_go_where_their_route_says() {
    use crate::capability_routes::{ROUTES, RouteDef};
    use devforge_settings::Layer;

    let f = fixture();
    f.servers.add(ServerDef {
        id: "second".into(),
        ..def()
    });
    let (fake, second) = ("com.example.sample/fake", "com.example.sample/second");
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "hello TODO\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    until("both servers have the document", || {
        f.servers
            .running()
            .iter()
            .filter(|r| lock(&r.documents).contains_key(&info.id))
            .count()
            == 2
    });
    let order = |capability: &str| -> Vec<String> {
        f.servers
            .routed(info.id, None, None, capability)
            .expect("routed")
            .into_iter()
            .map(|(provider, _)| provider)
            .collect()
    };
    assert_eq!(order("completion"), [fake, second], "the declared order");

    // Only the first one's problems show.
    until("only the first server's problems show", || {
        let layers: Vec<String> = f
            .decorations
            .get(info.id)
            .into_iter()
            .map(|l| l.layer)
            .collect();
        layers == ["lsp:com.example.sample/fake"]
    });

    f.servers.add_route(RouteDef {
        plugin: def().plugin,
        language: "plaintext".into(),
        capability: "completion".into(),
        providers: vec![second.into()],
    });
    assert_eq!(order("completion"), [second, fake], "a plugin's default");
    assert_eq!(order("hover"), [fake, second]);

    f.settings
        .settings()
        .set(
            Layer::User,
            ROUTES,
            Some(json!({ "plaintext": { "completion": fake, "hover": "off" } })),
        )
        .expect("set");
    assert_eq!(order("completion"), [fake, second], "the user's choice");
    let now = f.servers.info(info.id);
    assert_eq!(now["completion"], json!(true));
    assert_eq!(now["hover"], json!(false));
    assert_eq!(
        f.servers.hover(info.id, info.version, 2).expect("hover"),
        Value::Null
    );
    let found = f
        .servers
        .completion(info.id, info.version, 2, None)
        .expect("completion");
    assert_eq!(found.items.len(), 2);

    let routes = f.servers.routes();
    let language = &routes["languages"][0];
    assert_eq!(language["id"], json!("plaintext"));
    let completion = &language["capabilities"][0];
    assert_eq!(completion["id"], json!("completion"));
    assert_eq!(completion["choice"], json!(fake));
    assert_eq!(completion["providers"][0]["id"], json!(second));
    assert_eq!(completion["providers"][0]["name"], json!("plugin.name"));
    assert_eq!(language["capabilities"][1]["choice"], json!("off"));
}

#[test]
fn a_plugin_service_answers_definitions_beside_the_servers() {
    use crate::capability_routes::ROUTES;
    use devforge_settings::Layer;

    let f = fixture();
    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({
                "id": "svc",
                "language": "plaintext",
                "impl": "native",
                "extensions": [".txt"],
                "capabilities": ["definition"],
            }),
        )
        .expect("service"),
    );
    let asked: Arc<Mutex<Vec<(String, String, Value)>>> = Arc::default();
    let heard = Arc::clone(&asked);
    f.servers
        .set_caller(move |plugin, implementation, method, args| {
            heard.lock().expect("asked").push((
                format!("{plugin}/{implementation}"),
                method.into(),
                args.clone(),
            ));
            // The second "héllo": bytes 13 to 19.
            Ok(json!([{ "path": args["path"], "start": 13, "end": 19 }]))
        });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "héllo world héllo\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    let (server, native) = ("com.example.sample/fake", "com.example.native/svc");
    let order: Vec<String> = f
        .servers
        .routed(info.id, None, Some("definitionProvider"), "definition")
        .expect("routed")
        .into_iter()
        .map(|(provider, _)| provider)
        .collect();
    assert_eq!(order, [server, native], "services come after the servers");
    let hover: Vec<String> = f
        .servers
        .routed(info.id, None, Some("hoverProvider"), "hover")
        .expect("routed")
        .into_iter()
        .map(|(provider, _)| provider)
        .collect();
    assert_eq!(hover, [server], "only what a service declares");

    let place = |found: &Value| {
        (
            found[0]["range"]["start"]["character"].clone(),
            found[0]["range"]["end"]["character"].clone(),
        )
    };
    // The server answers first: the first use.
    let found = f
        .servers
        .definition(info.id, info.version, 13)
        .expect("server");
    assert_eq!(place(&found), (json!(0), json!(5)));
    assert!(asked.lock().expect("asked").is_empty());

    f.settings
        .settings()
        .set(
            Layer::User,
            ROUTES,
            Some(json!({ "plaintext": { "definition": native } })),
        )
        .expect("set");
    let found = f
        .servers
        .definition(info.id, info.version, 13)
        .expect("service");
    assert_eq!(place(&found), (json!(12), json!(17)));
    // The same file, whichever separators the answer writes.
    assert_eq!(
        found[0]["path"].as_str().map(std::path::PathBuf::from),
        Some(file.clone())
    );
    let asked = asked.lock().expect("asked").clone();
    assert_eq!(asked.len(), 1);
    let (code, method, args) = &asked[0];
    assert_eq!(
        (code.as_str(), method.as_str()),
        ("com.example.native/native", "definition")
    );
    // Page offset 13 is the second "é", byte 14.
    assert_eq!(args["offset"], json!(14));
    assert_eq!(args["version"], json!(info.version));
    assert_eq!(args["text"], json!("héllo world héllo\n"));

    let routes = f.servers.routes();
    let definition = routes["languages"][0]["capabilities"]
        .as_array()
        .expect("capabilities")
        .iter()
        .find(|c| c["id"] == json!("definition"))
        .cloned()
        .expect("definition");
    let ids: Vec<&Value> = definition["providers"]
        .as_array()
        .expect("providers")
        .iter()
        .map(|p| &p["id"])
        .collect();
    assert_eq!(ids, [&json!(server), &json!(native)]);
    assert_eq!(definition["providers"][1]["name"], json!("native.name"));
}

#[test]
fn implementations_and_types_are_asked_like_definitions() {
    let f = fixture();
    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({
                "id": "svc",
                "language": "plaintext",
                "impl": "native",
                "extensions": [".txt"],
                "capabilities": ["typeDefinition", "hover", "completion"],
                "triggers": ["#"],
            }),
        )
        .expect("service"),
    );
    let asked: Arc<Mutex<Vec<String>>> = Arc::default();
    let heard = Arc::clone(&asked);
    f.servers
        .set_caller(move |_plugin, _implementation, method, args| {
            heard.lock().expect("asked").push(method.into());
            if method == "hover" {
                return Ok(json!({ "markdown": "*native*", "start": 4, "end": 7 }));
            }
            if method == "completion" {
                return Ok(json!({ "items": [{ "label": "native", "kind": "field" }] }));
            }
            Ok(json!([{ "path": args["path"], "start": 0, "end": 3 }]))
        });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);

    let can = f.servers.info(info.id);
    assert_eq!(can["implementation"], json!(true), "the server offers it");
    assert_eq!(can["typeDefinition"], json!(true), "the service offers it");

    // The server: every later "one".
    let found = f
        .servers
        .implementation(info.id, info.version, 1)
        .expect("implementation");
    let columns: Vec<&Value> = found
        .as_array()
        .expect("places")
        .iter()
        .map(|t| &t["range"]["start"]["character"])
        .collect();
    assert_eq!(columns, [&json!(8), &json!(12)]);
    assert_eq!(
        found[0]["preview"],
        json!("one two one one"),
        "several come with their lines"
    );
    assert!(asked.lock().expect("asked").is_empty());

    // A service's hover, once routed first.
    use devforge_settings::Layer;
    f.settings
        .settings()
        .set(
            Layer::User,
            crate::capability_routes::ROUTES,
            Some(json!({ "plaintext": { "hover": "com.example.native/svc" } })),
        )
        .expect("route");
    let found = f.servers.hover(info.id, info.version, 5).expect("hover");
    assert_eq!(found, json!({ "markdown": "*native*", "from": 4, "to": 7 }));

    // Its completions once routed first, and its trigger characters.
    f.settings
        .settings()
        .set(
            Layer::User,
            crate::capability_routes::ROUTES,
            Some(json!({ "plaintext": { "completion": "com.example.native/svc" } })),
        )
        .expect("route");
    let triggers = f.servers.info(info.id)["triggerCharacters"].clone();
    assert!(
        triggers.as_array().expect("triggers").contains(&json!("#")),
        "{triggers}"
    );
    let found = f
        .servers
        .completion(info.id, info.version, 6, Some("#"))
        .expect("completion");
    let labels: Vec<&str> = found.items.iter().map(|i| i.label.as_str()).collect();
    assert_eq!(labels, ["native"]);
    assert_eq!(
        (found.items[0].from, found.items[0].to, found.items[0].kind),
        (4, 6, Some("field"))
    );
    asked.lock().expect("asked").clear();

    // Only the service answers types; it is asked by the capability's name.
    let found = f
        .servers
        .type_definition(info.id, info.version, 5)
        .expect("type");
    assert_eq!(found[0]["range"]["end"]["character"], json!(3));
    assert_eq!(*asked.lock().expect("asked"), ["typeDefinition"]);
}

#[test]
fn shadow_mode_keeps_what_both_providers_answered() {
    use crate::capability_routes::SHADOW;
    use devforge_settings::Layer;

    let f = fixture();
    f.servers.add(ServerDef {
        id: "second".into(),
        ..def()
    });
    let records = f.dir.path().join("shadow");
    f.servers
        .set_shadow_log(Arc::new(devforge_shadow::Log::new(&records)));
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "hello TODO\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    until("both servers have the document", || {
        f.servers
            .running()
            .iter()
            .filter(|r| lock(&r.documents).contains_key(&info.id))
            .count()
            == 2
    });
    f.settings
        .settings()
        .set(Layer::User, SHADOW, Some(json!(true)))
        .expect("shadow on");
    let found = f
        .servers
        .completion(info.id, info.version, 2, None)
        .expect("completion");
    assert_eq!(found.items.len(), 2);

    let mut kept = Vec::new();
    until("the comparison was kept", || {
        kept = devforge_shadow::read_dir(&records).expect("read").0;
        !kept.is_empty()
    });
    let record = &kept[0];
    assert_eq!(record.capability, "completion");
    assert_eq!(record.language, "plaintext");
    assert_eq!(record.used, "com.example.sample/fake");
    assert_eq!(record.other, "com.example.sample/second");
    // The same fake server behind both: they agree.
    assert!(record.same(), "{record:?}");
    assert_eq!(record.file, devforge_shadow::fingerprint("hello TODO\n"));
}

#[test]
fn a_plugin_sends_its_server_a_request_of_its_own() {
    let f = fixture();
    let plugin = def().plugin;
    f.servers.remove_plugin(&plugin);
    f.servers.add(ServerDef {
        launch: Launch::Code {
            implementation: "server".into(),
        },
        ..def()
    });
    f.servers
        .set_caller(|_plugin, _implementation, _method, _args| {
            Ok(json!({ "command": fake_language_server() }))
        });
    let send = |params: serde_json::Value| {
        f.servers
            .plugin_request(&plugin, "language/request", params)
    };
    assert_eq!(
        send(json!({ "server": "fake", "method": "fake/text", "params": { "uri": "file:///x" } }))
            .expect_err("none runs")
            .code(),
        "language.server-not-running"
    );
    assert_eq!(
        send(json!({ "project": f.dir.path(), "server": "fake", "method": "fake/text", "params": { "uri": "file:///x" } }))
            .expect("started for the project"),
        json!(null)
    );
    assert_eq!(
        send(json!({ "server": "fake", "method": "fake/text", "params": { "uri": "file:///x" } }))
            .expect("any running one"),
        json!(null)
    );
    assert_eq!(
        send(json!({ "server": "fake", "method": "shutdown" }))
            .expect_err("the core's")
            .code(),
        "language.request-refused"
    );
    assert_eq!(
        send(json!({ "server": "other", "method": "fake/text" }))
            .expect_err("unknown")
            .code(),
        "language.server-unknown"
    );
}

#[test]
fn a_service_answers_a_hierarchy_and_what_is_under_its_items() {
    let f = fixture();
    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({
                "id": "svc",
                "language": "plaintext",
                "impl": "native",
                "extensions": [".txt"],
                "capabilities": ["typeHierarchy", "callHierarchy"],
            }),
        )
        .expect("service"),
    );
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let heard = Arc::clone(&asked);
    f.servers.set_caller(move |_plugin, _implementation, method, args| {
        heard.lock().expect("asked").push(json!([method, args.get("direction")]));
        let path = args["path"].clone();
        if args.get("item").is_some() {
            let path = args["item"]["path"].clone();
            return Ok(json!([{
                "name": "Under", "kind": "class", "path": path, "start": 8, "end": 11,
                "calls": [{ "path": path, "start": 4, "end": 7 }],
            }]));
        }
        Ok(json!([{ "name": "Top", "kind": "interface", "detail": "a", "path": path, "start": 0, "end": 3 }]))
    });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    let can = f.servers.info(info.id);
    assert_eq!(
        (&can["typeHierarchy"], &can["callHierarchy"]),
        (&json!(true), &json!(true))
    );

    let items = f
        .servers
        .hierarchy(Hierarchy::Type, info.id, info.version, 1)
        .expect("hierarchy");
    let top = &items[0];
    assert_eq!(
        (
            &top["name"],
            &top["kind"],
            &top["provider"],
            &top["target"]["range"]["end"]["character"]
        ),
        (
            &json!("Top"),
            &json!("interface"),
            &json!("com.example.native/svc"),
            &json!(3)
        )
    );
    let under = f
        .servers
        .hierarchy_children(
            Hierarchy::Type,
            info.id,
            "subtypes",
            "com.example.native/svc",
            &top["data"],
        )
        .expect("children");
    assert_eq!(under[0]["name"], json!("Under"));
    assert_eq!(
        under[0]["calls"][0]["range"]["start"]["character"],
        json!(4)
    );
    assert!(
        f.servers
            .hierarchy_children(
                Hierarchy::Type,
                info.id,
                "incoming",
                "com.example.native/svc",
                &top["data"]
            )
            .is_err(),
        "a type hierarchy has no callers"
    );
    assert_eq!(
        *asked.lock().expect("asked"),
        [
            json!(["typeHierarchy", null]),
            json!(["typeHierarchy", "subtypes"])
        ]
    );
}

#[test]
fn a_file_its_plugin_serves_reaches_the_servers_of_that_plugin_by_its_own_uri() {
    let f = fixture();
    let systems = Arc::new(crate::file_systems::FileSystems::new(Arc::clone(
        f.documents.vfs(),
    )));
    systems.set_caller(|_plugin, _implementation, _method, _args, _timeout| {
        Ok(json!({ "text": "hello TODO\n" }))
    });
    let own = PluginId::parse("com.example.sample").expect("id");
    let other = PluginId::parse("com.example.other").expect("id");
    for (plugin, scheme) in [(&own, "jdt"), (&other, "zip")] {
        systems
            .add(
                crate::file_systems::file_system(plugin, &json!({ "scheme": scheme, "impl": "d" }))
                    .expect("def"),
            )
            .expect("add");
    }
    let served = Arc::clone(&systems);
    f.servers
        .set_scheme_owner(move |scheme| served.owner(scheme));

    // What a server named it with: `jdt://contents/lib.jar/org/Notes.txt`.
    let uri = "jdt://contents/lib.jar/org/Notes.txt";
    let path = devforge_lsp_bridge::uri::location_path(uri).expect("path");
    let info = f
        .documents
        .open_path(WINDOW, devforge_vfs::VfsPath::parse(&path).expect("vfs"))
        .expect("open");
    let running = ready(&f.servers, info.id);
    assert_eq!(
        lock(&running.documents)[&info.id].uri(),
        uri,
        "the server knows it by the URI it named"
    );
    let text = running
        .server
        .request("fake/text", json!({ "uri": uri }), Duration::from_secs(5))
        .expect("text");
    assert_eq!(text, json!("hello TODO\n"));

    // Served by another plugin: not for this server.
    let foreign =
        devforge_lsp_bridge::uri::location_path("zip://x/lib.zip/Other.txt").expect("path");
    let foreign = f
        .documents
        .open_path(WINDOW, devforge_vfs::VfsPath::parse(&foreign).expect("vfs"))
        .expect("open");
    std::thread::sleep(Duration::from_millis(200));
    assert!(!lock(&running.documents).contains_key(&foreign.id));
}

#[test]
fn problems_come_from_a_plugin_service_only_when_it_is_routed_first() {
    use crate::capability_routes::ROUTES;
    use devforge_settings::Layer;

    let f = fixture();
    let manifest = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    let service = |capabilities: Value| {
        crate::language_services::service_def(
            &manifest,
            &json!({
                "id": "svc",
                "language": "plaintext",
                "impl": "native",
                "extensions": [".txt"],
                "capabilities": capabilities,
            }),
        )
        .expect("service")
    };
    let native = PluginId::parse("com.example.native").expect("id");
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "hello TODO\n").expect("write");

    // A service that gives no problems never does.
    f.servers.add_service(service(json!(["definition"])));
    assert!(!f.servers.problems_from(&native, &file));

    f.servers.remove_plugin(&native);
    f.servers.add_service(service(json!(["diagnostics"])));
    // After the language server declared for the file, by default.
    assert!(!f.servers.problems_from(&native, &file));
    assert!(
        !f.servers.problems_from(&native, &f.dir.path().join("a.rs")),
        "not its file"
    );

    // Put first, it gives them, and the server's are not shown.
    f.settings
        .settings()
        .set(
            Layer::User,
            ROUTES,
            Some(json!({ "plaintext": { "diagnostics": "com.example.native/svc" } })),
        )
        .expect("set");
    assert!(f.servers.problems_from(&native, &file));
    let info = f.documents.open(WINDOW, &file).expect("open");
    let running = ready(&f.servers, info.id);
    assert!(
        !f.servers
            .first_for_problems(&[Arc::clone(&running)], &running)
    );
}

#[test]
fn a_plugin_service_gives_signature_help_and_inlay_hints() {
    let f = fixture();
    let manifest = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &manifest,
            &json!({
                "id": "svc",
                "language": "plaintext",
                "impl": "native",
                "extensions": [".txt"],
                "capabilities": ["signatureHelp", "inlayHints"],
                "signatureTriggers": ["("],
            }),
        )
        .expect("service"),
    );
    let asked: Arc<Mutex<Vec<(String, Value)>>> = Arc::default();
    let heard = Arc::clone(&asked);
    f.servers
        .set_caller(move |_plugin, _implementation, method, args| {
            heard
                .lock()
                .expect("asked")
                .push((method.into(), args.clone()));
            Ok(match method {
                // "é" takes two bytes: the parameter is bytes 3 to 6 of the label.
                "signatureHelp" => json!({
                    "signatures": [{ "label": "fé(int a)", "parameters": [[4, 9]], "active": 0 }],
                }),
                // Before "x" of "f(é, x)": byte 6.
                _ => json!([{ "offset": 6, "label": "b:", "kind": "parameter", "padRight": true }]),
            })
        });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "f(é, x)\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);

    let can = f.servers.info(info.id);
    assert_eq!(can["signatureHelp"], json!(true));
    assert_eq!(can["signatureTriggers"], json!(["("]));
    assert_eq!(can["inlayHints"], json!(true));

    let help = f
        .servers
        .signature_help(info.id, info.version, 2, Some("("))
        .expect("help");
    assert_eq!(help["signatures"][0]["parameters"], json!([[3, 8]]));
    assert_eq!(help["signatures"][0]["activeParameter"], json!(0));
    assert_eq!(asked.lock().expect("asked")[0].1["offset"], json!(2));
    // A character the service does not take asks nothing.
    let none = f
        .servers
        .signature_help(info.id, info.version, 4, Some(","))
        .expect("none");
    assert_eq!(none, Value::Null);
    assert_eq!(asked.lock().expect("asked").len(), 1);

    let hints = f
        .servers
        .inlay_hints(info.id, info.version, 0, 7)
        .expect("hints");
    assert_eq!(hints[0]["offset"], json!(5));
    assert_eq!(hints[0]["padRight"], json!(true));
    let (method, args) = asked.lock().expect("asked")[1].clone();
    assert_eq!(method, "inlayHints");
    assert_eq!(
        (args["start"].clone(), args["end"].clone()),
        (json!(0), json!(8))
    );
}

#[test]
fn a_server_gives_the_outline_of_its_file() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one é\n\ntwo\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["outline"], json!(true));
    let outline = f.servers.outline(info.id, info.version).expect("outline");
    let shown: Vec<_> = outline
        .iter()
        .map(|i| (i.name.as_str(), i.kind, i.from, i.to))
        .collect();
    assert_eq!(
        shown,
        [("one", "function", 0, 5), ("two", "function", 7, 10)]
    );
    // Of another version than the servers know there is none.
    let error = f
        .servers
        .outline(info.id, info.version + 1)
        .expect_err("outdated");
    assert_eq!(error.code().to_string(), "language.outdated");
}

#[test]
fn renames_come_from_a_server_or_a_service_as_change_sets() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["rename"], json!(true));

    // The server: the word, wherever it is.
    let prepared = f
        .servers
        .prepare_rename(info.id, info.version, 5)
        .expect("prepare");
    assert_eq!(
        prepared,
        json!({ "start": 4, "end": 7, "name": "two", "textOccurrences": false, "plugin": null })
    );
    let renamed = f
        .servers
        .rename(info.id, info.version, 1, "uno", false)
        .expect("rename");
    assert_eq!(renamed["plugin"], json!(null));
    assert_eq!(renamed["changeSet"]["title"], "refactor.rename.title");
    let edits = &renamed["changeSet"]["changes"][0]["edits"];
    assert_eq!(
        edits,
        &json!([
            { "start": 0, "end": 3, "old": "one", "text": "uno" },
            { "start": 8, "end": 11, "old": "one", "text": "uno" },
        ])
    );

    // A service, once routed first: its change set as it is, its problems with its name.
    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["rename"] }),
        )
        .expect("service"),
    );
    f.servers.set_caller(|_plugin, _implementation, method, args| {
        Ok(match (method, args["offset"].as_u64()) {
            ("prepareRename", Some(0)) => json!({ "problem": "native.rename.no" }),
            ("prepareRename", _) => json!({ "start": 4, "end": 7, "name": "two", "textOccurrences": true }),
            _ => json!({ "title": "native.rename.title", "changes": [], "seen": args["newName"] }),
        })
    });
    use devforge_settings::Layer;
    f.settings
        .settings()
        .set(
            Layer::User,
            crate::capability_routes::ROUTES,
            Some(json!({ "plaintext": { "rename": "com.example.native/svc" } })),
        )
        .expect("route");
    assert_eq!(
        f.servers
            .prepare_rename(info.id, info.version, 0)
            .expect("problem"),
        json!({ "problem": "native.rename.no", "plugin": "com.example.native" })
    );
    assert_eq!(
        f.servers
            .prepare_rename(info.id, info.version, 5)
            .expect("prepare")["textOccurrences"],
        json!(true)
    );
    let renamed = f
        .servers
        .rename(info.id, info.version, 5, "dos", true)
        .expect("rename");
    assert_eq!(renamed["plugin"], "com.example.native");
    assert_eq!(renamed["changeSet"]["seen"], "dos");
}

#[test]
fn moves_come_only_from_services() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(
        f.servers.info(info.id)["move"],
        json!(false),
        "servers do not move"
    );
    assert_eq!(
        f.servers
            .prepare_move(info.id, info.version, 1)
            .expect("nothing"),
        json!(null)
    );

    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["move"] }),
        )
        .expect("service"),
    );
    f.servers
        .set_caller(|_plugin, _implementation, method, args| {
            Ok(if method == "prepareMove" {
                json!({ "kind": "class", "name": "One", "from": "a", "packages": ["a", "b"] })
            } else {
                json!({ "title": "native.move.title", "changes": [], "to": args["target"] })
            })
        });
    assert_eq!(f.servers.info(info.id)["move"], json!(true));
    let subject = f
        .servers
        .prepare_move(info.id, info.version, 1)
        .expect("prepare");
    assert_eq!(
        (&subject["name"], &subject["plugin"]),
        (&json!("One"), &json!("com.example.native"))
    );
    let moved = f
        .servers
        .move_to(info.id, info.version, 1, json!({ "target": "b" }))
        .expect("move");
    assert_eq!(moved["changeSet"]["to"], "b");
    assert_eq!(moved["plugin"], "com.example.native");
}

#[test]
fn extractions_come_only_from_services_in_utf16() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    // Two bytes before the expression, one UTF-16 unit.
    std::fs::write(&file, "é one + two\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["extract"], json!(false));
    assert_eq!(
        f.servers
            .prepare_extract(info.id, info.version, (2, 11), "variable")
            .expect("nothing"),
        json!(null)
    );

    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["extract"] }),
        )
        .expect("service"),
    );
    f.servers
        .set_caller(|_plugin, _implementation, method, args| {
            Ok(match method {
                "prepareExtract" if args["start"] == args["end"] => json!({
                    "choices": [{ "start": 3, "end": 6, "text": "one" }, { "start": 3, "end": 12, "text": "one + two" }],
                }),
                "prepareExtract" => json!({
                    "start": args["start"], "end": args["end"], "type": "int",
                    "names": ["sum"], "occurrences": 1, "kind": args["kind"],
                }),
                _ => json!({ "title": "native.extract.title", "changes": [], "name": args["name"], "all": args["all"] }),
            })
        });
    assert_eq!(f.servers.info(info.id)["extract"], json!(true));
    let target = f
        .servers
        .prepare_extract(info.id, info.version, (2, 11), "variable")
        .expect("prepare");
    assert_eq!(
        (
            &target["start"],
            &target["end"],
            &target["kind"],
            &target["plugin"]
        ),
        (
            &json!(2),
            &json!(11),
            &json!("variable"),
            &json!("com.example.native")
        )
    );
    let choices = f
        .servers
        .prepare_extract(info.id, info.version, (2, 2), "variable")
        .expect("choices");
    assert_eq!(
        choices["choices"][1],
        json!({ "start": 2, "end": 11, "text": "one + two" })
    );
    let extracted = f
        .servers
        .extract(info.id, info.version, (2, 11), "variable", "sum", true)
        .expect("extract");
    assert_eq!(
        (
            &extracted["changeSet"]["name"],
            &extracted["changeSet"]["all"]
        ),
        (&json!("sum"), &json!(true))
    );
    assert_eq!(extracted["plugin"], "com.example.native");
}

#[test]
fn inlines_come_only_from_services() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["inline"], json!(false));
    assert_eq!(
        f.servers
            .prepare_inline(info.id, info.version, 1)
            .expect("nothing"),
        json!(null)
    );

    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["inline"] }),
        )
        .expect("service"),
    );
    f.servers
        .set_caller(|_plugin, _implementation, method, args| {
            Ok(if method == "prepareInline" {
                json!({ "kind": "variable", "name": "one", "occurrences": 2, "here": false })
            } else {
                json!({ "title": "native.inline.title", "changes": [], "all": args["all"] })
            })
        });
    assert_eq!(f.servers.info(info.id)["inline"], json!(true));
    let subject = f
        .servers
        .prepare_inline(info.id, info.version, 1)
        .expect("prepare");
    assert_eq!(
        (&subject["name"], &subject["plugin"]),
        (&json!("one"), &json!("com.example.native"))
    );
    let inlined = f
        .servers
        .inline(info.id, info.version, 1, true)
        .expect("inline");
    assert_eq!(inlined["changeSet"]["all"], true);
    assert_eq!(inlined["plugin"], "com.example.native");
}

#[test]
fn signatures_come_only_from_services() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["changeSignature"], json!(false));

    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["changeSignature"] }),
        )
        .expect("service"),
    );
    f.servers
        .set_caller(|_plugin, _implementation, method, args| {
            Ok(if method == "prepareChangeSignature" {
                json!({ "name": "one", "returnType": "void", "parameters": [], "methods": 1 })
            } else {
                json!({ "title": "native.signature.title", "changes": [], "asked": args["signature"] })
            })
        });
    assert_eq!(f.servers.info(info.id)["changeSignature"], json!(true));
    let subject = f
        .servers
        .prepare_signature(info.id, info.version, 1)
        .expect("prepare");
    assert_eq!(subject["plugin"], "com.example.native");
    let changed = f
        .servers
        .change_signature(info.id, info.version, 1, json!({ "name": "two" }))
        .expect("change");
    assert_eq!(changed["changeSet"]["asked"]["name"], "two");
}

#[test]
fn safe_deletes_and_member_moves_come_only_from_services() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["safeDelete"], json!(false));
    assert_eq!(f.servers.info(info.id)["moveMembers"], json!(false));

    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["safeDelete", "moveMembers"] }),
        )
        .expect("service"),
    );
    f.servers
        .set_caller(|_plugin, _implementation, method, args| {
            Ok(match method {
                "prepareSafeDelete" => json!({ "kind": "field", "name": "one", "usages": 2 }),
                "prepareMoveMembers" => json!({ "class": "A", "direction": args["direction"] }),
                _ => json!({ "title": "native.title", "changes": [], "asked": args }),
            })
        });
    let subject = f
        .servers
        .prepare_safe_delete(info.id, info.version, 1)
        .expect("prepare");
    assert_eq!(subject["usages"], 2);
    assert_eq!(subject["plugin"], "com.example.native");
    let deleted = f
        .servers
        .safe_delete(info.id, info.version, 1)
        .expect("delete");
    assert_eq!(deleted["changeSet"]["title"], "native.title");
    let members = f
        .servers
        .prepare_move_members(info.id, info.version, 1, false)
        .expect("members");
    assert_eq!(members["direction"], "down");
    let moved = f
        .servers
        .move_members(
            info.id,
            info.version,
            1,
            json!({ "direction": "up", "members": [3], "target": "B" }),
        )
        .expect("move");
    assert_eq!(moved["changeSet"]["asked"]["members"], json!([3]));
    assert_eq!(moved["changeSet"]["asked"]["target"], "B");
}

#[test]
fn quick_fixes_come_only_from_services() {
    let f = fixture();
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "one two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    assert_eq!(f.servers.info(info.id)["quickFix"], json!(false));
    assert_eq!(
        f.servers
            .quick_fixes(info.id, info.version, 1)
            .expect("none"),
        Value::Null
    );

    let service = Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.native"
name = "native.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest");
    f.servers.add_service(
        crate::language_services::service_def(
            &service,
            &json!({ "id": "svc", "language": "plaintext", "impl": "native", "extensions": [".txt"], "capabilities": ["quickFix"] }),
        )
        .expect("service"),
    );
    f.servers
        .set_caller(|_plugin, _implementation, method, args| {
            Ok(match method {
                "quickFixes" => json!({ "fixes": [{ "id": "remove", "title": "native.remove" }] }),
                _ => json!({ "title": "native.title", "changes": [], "fix": args["fix"] }),
            })
        });
    assert_eq!(f.servers.info(info.id)["quickFix"], json!(true));
    let fixes = f
        .servers
        .quick_fixes(info.id, info.version, 1)
        .expect("fixes");
    assert_eq!(fixes["fixes"][0]["id"], "remove");
    assert_eq!(fixes["plugin"], "com.example.native");
    let fixed = f
        .servers
        .quick_fix(info.id, info.version, 1, "remove")
        .expect("fix");
    assert_eq!(fixed["changeSet"]["fix"], "remove");
}

#[test]
fn a_service_that_adds_is_asked_first_and_its_completions_join_the_others() {
    let f = fixture();
    let service = |name: &str, adds: bool| {
        let manifest = Manifest::parse(&format!(
            "schema = 1\n[plugin]\nid = \"com.example.{name}\"\nname = \"n\"\nversion = \"1.0.0\"\n\
             [compatibility]\nplatform = \">=0.1.0\"\n"
        ))
        .expect("manifest");
        let payload = json!({
            "id": "svc", "language": "plaintext", "impl": name, "extensions": [".txt"],
            "capabilities": ["completion", "definition"], "adds": adds,
        });
        crate::language_services::service_def(&manifest, &payload).expect("service")
    };
    f.servers.add_service(service("usual", false));
    f.servers.add_service(service("special", true));
    f.servers
        .set_caller(|_plugin, implementation, method, args| {
            let special = args["offset"] == json!(1);
            Ok(match (implementation, method) {
                ("special", _) if !special => json!(null),
                (_, "definition") => {
                    let start = if implementation == "special" { 4 } else { 8 };
                    json!([{ "path": args["path"], "start": start, "end": start + 1 }])
                }
                _ => json!({ "items": [{ "label": format!("o{implementation}") }] }),
            })
        });
    let file = f.dir.path().join("a.md");
    std::fs::write(&file, "x").expect("write");
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "o two one\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, info.id);
    f.servers.remove_plugin(&def().plugin);
    let complete = |offset| {
        let found = f
            .servers
            .completion(info.id, info.version, offset, None)
            .expect("completion");
        let mut items = found.items;
        items.sort_by(|a, b| a.sort.cmp(&b.sort));
        items.into_iter().map(|i| i.label).collect::<Vec<_>>()
    };
    assert_eq!(complete(1), ["ospecial", "ousual"]);
    assert_eq!(complete(0), ["ousual"]);
}

#[test]
fn a_service_answers_for_its_language_inside_files_of_others() {
    use crate::structure::{ProviderDef, Structures};

    let f = fixture();
    let manifest = |name: &str| {
        Manifest::parse(&format!(
            "schema = 1\n[plugin]\nid = \"com.example.{name}\"\nname = \"n\"\nversion = \"1.0.0\"\n\
             [compatibility]\nplatform = \">=0.1.0\"\n"
        ))
        .expect("manifest")
    };
    let structures = Arc::new(Structures::new());
    structures.add(ProviderDef {
        plugin: manifest("host").id().clone(),
        language: "host".into(),
        implementation: "host".into(),
        extensions: vec![".host".into()],
        filenames: Vec::new(),
        within: None,
    });
    structures.add_injector(
        crate::injection::injector_def(
            manifest("guest").id(),
            &json!({ "host": "host", "language": "guest", "place": "any" }),
        )
        .expect("injector"),
    );
    let reads = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = Arc::clone(&reads);
    structures.set_caller(move |_, _, _, _| {
        count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        // `é[one][two]`: what is between the brackets.
        Ok(json!({ "injections": [
            { "language": "guest", "pieces": [[3, 6], [8, 11]], "separator": " " }
        ] }))
    });
    f.servers.set_structures(Arc::downgrade(&structures));
    f.servers.add_service(
        crate::language_services::service_def(
            &manifest("guest"),
            &json!({
                "id": "svc", "language": "guest", "impl": "guest", "extensions": [".guest"],
                "capabilities": ["completion", "definition", "hover"], "triggers": ["."],
                "injected": true,
            }),
        )
        .expect("service"),
    );
    let asked: Arc<Mutex<Vec<Value>>> = Arc::default();
    let heard = Arc::clone(&asked);
    f.servers.set_caller(move |_, _, method, args| {
        heard.lock().expect("asked").push(args.clone());
        Ok(match method {
            "completion" => json!({ "items": [
                { "label": "twice" },
                { "label": "over both", "start": 0, "end": 6 },
            ] }),
            "hover" => json!({ "markdown": "two", "start": 4, "end": 7 }),
            _ => json!([{ "path": args["path"], "start": 0, "end": 3 }]),
        })
    });
    let file = f.dir.path().join("a.host");
    std::fs::write(&file, "é[one][two]\n").expect("write");
    let info = f.documents.open(WINDOW, &file).expect("open");

    let what = f.servers.info(info.id);
    assert_eq!(what["completion"], json!(true));
    assert_eq!(what["definition"], json!(true));
    assert_eq!(what["triggerCharacters"], json!(["."]));

    // After `tw`: page offset 9, byte 10, and byte 6 of `one two`.
    let found = f
        .servers
        .completion(info.id, info.version, 9, None)
        .expect("completion");
    assert_eq!(found.items.len(), 1, "one that is over a tag is left out");
    assert_eq!((found.items[0].from, found.items[0].to), (7, 9));
    {
        let asked = asked.lock().expect("asked");
        assert_eq!(asked[0]["text"], json!("one two"));
        assert_eq!(asked[0]["offset"], json!(6));
        assert_eq!(asked[0]["injected"], json!(true));
        assert!(
            asked[0]["path"]
                .as_str()
                .is_some_and(|p| p.ends_with("a.host#0"))
        );
    }
    let hover = f.servers.hover(info.id, info.version, 8).expect("hover");
    assert_eq!((&hover["from"], &hover["to"]), (&json!(7), &json!(10)));
    let place = f
        .servers
        .definition(info.id, info.version, 8)
        .expect("definition");
    assert_eq!(place[0]["range"]["start"]["character"], json!(2));
    assert_eq!(
        place[0]["path"].as_str().map(std::path::PathBuf::from),
        Some(file)
    );
    assert_eq!(
        reads.load(std::sync::atomic::Ordering::SeqCst),
        1,
        "the text did not change"
    );

    // Outside the pieces nobody is asked.
    let before = asked.lock().expect("asked").len();
    let found = f
        .servers
        .completion(info.id, info.version, 0, None)
        .expect("completion");
    assert!(found.items.is_empty());
    assert_eq!(asked.lock().expect("asked").len(), before);
}

#[test]
fn a_librarys_file_is_shown_as_its_server_gives_it() {
    let f = fixture();
    f.servers.remove_plugin(&def().plugin);
    f.servers.add(ServerDef {
        shown_as: BTreeMap::from([(".class".into(), ".toy".into())]),
        ..def()
    });
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x\n").expect("write");
    let opened = f.documents.open(WINDOW, &file).expect("open");
    ready(&f.servers, opened.id);

    let uri = "jar:///libs/My%20Lib.jar!/org/Names.class";
    let path = devforge_lsp_bridge::uri::location_path(uri).expect("path");
    let shown = f.servers.running()[0].def.shown(PathBuf::from(path));
    let shown = shown.to_str().expect("text");
    assert!(shown.ends_with("/Names.toy"), "{shown}");
    let info = f.documents.open_requested(WINDOW, shown).expect("open");
    let text = |id| {
        let snapshot = f.documents.manager().snapshot(id).expect("snapshot");
        snapshot.text.to_string()
    };
    assert_eq!(text(info.id), format!("text of {uri}"));

    // A scheme only the server knows.
    let own = devforge_lsp_bridge::uri::location_path("fake://x/Other.txt").expect("path");
    let info = f.documents.open_requested(WINDOW, &own).expect("open");
    assert_eq!(text(info.id), "text of fake://x/Other.txt");

    f.servers.remove_plugin(&def().plugin);
    until("it stopped", || f.servers.running().is_empty());
    let gone = devforge_lsp_bridge::uri::location_path("jar:///no.jar!/B.class").expect("path");
    let refused = f.documents.open_requested(WINDOW, &gone).expect_err("none");
    assert!(format!("{refused:?}").contains("language.file-unavailable"));
}

#[test]
fn a_server_busy_with_the_project_is_said_to_be() {
    let f = fixture();
    let tasks = Arc::new(crate::tasks::Tasks::new());
    f.servers.set_tasks(Arc::downgrade(&tasks));
    let file = f.dir.path().join("a.txt");
    std::fs::write(&file, "x\n").expect("write");
    let opened = f.documents.open(WINDOW, &file).expect("open");
    let running = ready(&f.servers, opened.id);
    let tell = |method: &str, params: Value| {
        let told = json!({ "method": method, "params": params });
        let answer = running
            .server
            .request("fake/tell", told, Duration::from_secs(5));
        answer.expect("told");
    };
    tell(
        "$/progress",
        json!({ "token": 1, "value": { "kind": "begin", "title": "Importing" } }),
    );
    let absent = || f.servers.info(opened.id)["absent"].clone();
    until("it is busy", || absent()[0]["state"] == "loading");
    tell(
        "window/logMessage",
        json!({ "type": 3, "message": "with a tool" }),
    );
    tell(
        "$/progress",
        json!({ "token": 1, "value": { "kind": "end" } }),
    );
    until("it is done", || absent() == json!([]));
    let logs = tasks.logs(tasks.list()[0].id, 0);
    assert!(logs.iter().any(|line| line.text == "with a tool"));
}

#[test]
fn a_launch_may_name_the_folders_to_work_on() {
    let answer = json!({ "command": std::env::temp_dir().join("x"), "folders": ["/p/a"] });
    let start = launch_answer(&def(), Path::new("/p"), &answer).expect("launch");
    let Start::Now(launched) = start else {
        panic!("not now");
    };
    assert_eq!(launched.folders, [PathBuf::from("/p/a")]);
}
