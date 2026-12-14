use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::{Value, json};

use super::{CHANGED, ToolchainsPlugin};

/// Runs `calls` (UI requests: method and params) through the plugin's process protocol, each
/// once the one before is answered, as a window does; returns every message it sent back.
fn serve(plugin: ToolchainsPlugin, calls: &[(&str, Value)]) -> Vec<Value> {
    let (input, mut to_plugin) = std::io::pipe().expect("pipe");
    let (from_plugin, output) = std::io::pipe().expect("pipe");
    let served =
        std::thread::spawn(move || serve_on(std::io::BufReader::new(input), output, plugin));
    let mut from_plugin = std::io::BufReader::new(from_plugin);
    let mut out = Vec::new();
    for (index, (method, params)) in calls.iter().enumerate() {
        let id = index as i64 + 1;
        let request = RpcMessage::request(
            id,
            "plugin/uiRequest",
            json!({ "caller": { "window": "main" }, "method": method, "params": params }),
        );
        write_frame(&mut to_plugin, &request.encode()).expect("frame");
        loop {
            let frame = read_frame(&mut from_plugin)
                .expect("read")
                .expect("a message");
            let message = RpcMessage::decode(&frame).expect("message").to_json();
            let answered = message["id"] == id;
            out.push(message);
            if answered {
                break;
            }
        }
    }
    drop(to_plugin);
    served.join().expect("join").expect("served");
    out
}

/// The answer to request `id`.
fn answer(messages: &[Value], id: i64) -> &Value {
    messages
        .iter()
        .find(|message| message["id"] == id)
        .unwrap_or_else(|| panic!("no answer to {id}: {messages:?}"))
}

#[test]
fn the_ui_adds_lists_finds_and_removes_toolchains() {
    let data = tempfile::tempdir().expect("data");
    let home = data.path().join("jdk-21");
    std::fs::create_dir(&home).expect("home");
    let toolchain = json!({
        "kind": "jdk", "vendor": "temurin", "version": "21.0.5+11", "arch": "any",
        "home": home, "source": { "type": "manual" },
        "executables": { "java": home.join("bin/java") }
    });
    let id = "jdk:temurin:21.0.5+11:any";
    let messages = serve(
        ToolchainsPlugin::with_data(Some(data.path().to_path_buf())),
        &[
            ("toolchains/add", json!({ "toolchain": toolchain })),
            ("toolchains/setDefault", json!({ "id": id })),
            ("toolchains/list", json!({})),
            (
                "toolchains/find",
                json!({ "requirement": { "kind": "jdk", "version": "21" } }),
            ),
            ("toolchains/remove", json!({ "id": id })),
            ("toolchains/get", json!({ "id": id })),
            (
                "toolchains/find",
                json!({ "requirement": { "kind": "jdk" } }),
            ),
        ],
    );
    assert_eq!(answer(&messages, 1)["result"]["id"], id);
    let listed = &answer(&messages, 3)["result"];
    assert_eq!(listed[0]["id"], id);
    assert_eq!(listed[0]["default"], true);
    assert_eq!(listed[0]["missing"], false);
    assert_eq!(answer(&messages, 4)["result"]["id"], id);
    assert_eq!(answer(&messages, 6)["result"], Value::Null);
    assert_eq!(answer(&messages, 7)["result"], Value::Null);
    assert!(data.path().join(super::DATABASE).is_file());

    // Adding, choosing the default and removing are each announced to the UI.
    let changes = messages
        .iter()
        .filter(|message| message["method"] == "ui/emit" && message["params"]["topic"] == CHANGED)
        .count();
    assert_eq!(changes, 3);
}

#[test]
fn bad_requests_come_back_as_error_codes() {
    let data = tempfile::tempdir().expect("data");
    let messages = serve(
        ToolchainsPlugin::with_data(Some(data.path().to_path_buf())),
        &[
            ("toolchains/get", json!({ "id": "not-an-id" })),
            ("toolchains/list", json!({ "kind": "Not A Kind" })),
            ("toolchains/remove", json!({ "id": "maven:-:3.9.9:any" })),
            ("toolchains/nothing", json!({})),
        ],
    );
    let code = |id: i64| answer(&messages, id)["error"]["data"]["code"].clone();
    assert_eq!(code(1), "toolchain.id-invalid");
    assert_eq!(code(2), "plugin.params.invalid");
    assert_eq!(code(3), "toolchain.unknown");
    assert_eq!(code(4), "plugin.ui-request.unsupported");
}

#[test]
fn without_a_data_folder_the_registry_is_unavailable() {
    let messages = serve(
        ToolchainsPlugin::with_data(None),
        &[("toolchains/list", json!({}))],
    );
    assert_eq!(
        answer(&messages, 1)["error"]["data"]["code"],
        "toolchains.no-data"
    );
}

/// The IDE's end of the plugin served on pipes, for calls that ask the IDE back.
struct Ide {
    to_plugin: std::io::PipeWriter,
    from_plugin: std::io::BufReader<std::io::PipeReader>,
    served: std::thread::JoinHandle<devforge_base::Result<()>>,
}

impl Ide {
    fn start(plugin: ToolchainsPlugin) -> Self {
        let (input, to_plugin) = std::io::pipe().expect("pipe");
        let (from_plugin, output) = std::io::pipe().expect("pipe");
        let served =
            std::thread::spawn(move || serve_on(std::io::BufReader::new(input), output, plugin));
        Self {
            to_plugin,
            from_plugin: std::io::BufReader::new(from_plugin),
            served,
        }
    }

    fn send(&mut self, message: &RpcMessage) {
        write_frame(&mut self.to_plugin, &message.encode()).expect("send");
    }

    /// The next message, skipping UI events.
    fn next(&mut self) -> Value {
        loop {
            let frame = read_frame(&mut self.from_plugin)
                .expect("read")
                .expect("a message");
            let message = RpcMessage::decode(&frame).expect("message").to_json();
            if message["method"] != "ui/emit" {
                return message;
            }
        }
    }

    /// Answers the plugin's next request, which must be `method`.
    fn answer(&mut self, method: &str, result: devforge_base::Result<Value>) -> Value {
        let request = self.next();
        assert_eq!(request["method"], method, "{request}");
        let id = request["id"].as_i64().expect("id");
        self.send(&RpcMessage::response(
            devforge_process_sdk::RpcId::Number(id),
            result,
        ));
        request["params"].clone()
    }

    fn finish(self) {
        drop(self.to_plugin);
        self.served.join().expect("join").expect("served");
    }
}

#[test]
fn detection_asks_each_provider_and_records_what_it_finds() {
    let data = tempfile::tempdir().expect("data");
    let jdk = data.path().join("jdk-21");
    std::fs::create_dir(&jdk).expect("jdk");
    let mut ide = Ide::start(ToolchainsPlugin::with_data(Some(data.path().to_path_buf())));
    let detect = RpcMessage::request(
        1,
        "plugin/uiRequest",
        json!({ "caller": { "window": "main" }, "method": "toolchains/detect", "params": {} }),
    );
    ide.send(&detect);

    let asked = ide.answer(
        "extensions/list",
        Ok(json!([
            { "plugin": "org.example.jvm", "id": "jdk", "callable": true, "data": { "kind": "jdk" } },
            { "plugin": "org.example.broken", "id": "x", "callable": true, "data": { "kind": "node" } },
            { "plugin": "org.example.notes", "id": "n", "callable": false, "data": {} },
        ])),
    );
    assert_eq!(asked, json!({ "point": super::PROVIDER_POINT }));

    let called = ide.answer(
        "extensions/call",
        Ok(json!({ "toolchains": [
            {
                "kind": "jdk", "vendor": "temurin", "version": "21.0.5+11", "arch": "aarch64",
                "home": jdk, "source": { "type": "detected", "how": "sdkman" },
                "features": ["javafx"]
            },
            // Its folder is gone: reported, not recorded.
            {
                "kind": "jdk", "version": "17", "arch": "x64", "home": data.path().join("gone"),
                "source": { "type": "detected", "how": "PATH" }
            },
            { "kind": "jdk", "version": "not a version" },
        ] })),
    );
    assert_eq!(called["plugin"], "org.example.jvm");
    assert_eq!(called["id"], "jdk");
    assert_eq!(called["method"], "detect");

    // A provider that fails is reported; the others still count.
    ide.answer(
        "extensions/call",
        Err(devforge_base::Error::new("node.broken")),
    );

    let answer = ide.next();
    let result = &answer["result"];
    assert_eq!(result["found"], 3, "{answer}");
    assert_eq!(result["added"], 1);
    assert_eq!(result["updated"], 0);
    let codes: Vec<&str> = result["problems"]
        .as_array()
        .expect("problems")
        .iter()
        .map(|p| p["error"]["code"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        codes,
        vec![
            "toolchain.home-missing",
            "plugin.params.invalid",
            "node.broken"
        ]
    );
    ide.finish();

    // What was found is in the registry.
    let registry =
        super::registry::Registry::open(&data.path().join(super::DATABASE)).expect("open");
    let listed = registry.list(None).expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(
        listed[0].toolchain.id.as_str(),
        "jdk:temurin:21.0.5+11:aarch64"
    );
    assert!(listed[0].toolchain.features.contains("javafx"));
}

#[test]
fn remote_packages_come_from_the_providers_of_the_kind_with_their_provider() {
    let data = tempfile::tempdir().expect("data");
    let mut ide = Ide::start(ToolchainsPlugin::with_data(Some(data.path().to_path_buf())));
    ide.send(&RpcMessage::request(
        1,
        "plugin/uiRequest",
        json!({
            "caller": { "window": "main" },
            "method": "toolchains/listRemote",
            "params": { "kind": "jdk", "query": { "version": "21" } },
        }),
    ));
    ide.answer(
        "extensions/list",
        Ok(json!([
            { "plugin": "org.example.jvm", "id": "jdk", "callable": true, "data": { "kind": "jdk" } },
            { "plugin": "org.example.node", "id": "node", "callable": true, "data": { "kind": "node" } },
            { "plugin": "org.example.odd", "id": "jdk2", "callable": true, "data": { "kind": "jdk" } },
        ])),
    );
    let asked = ide.answer(
        "extensions/call",
        Ok(json!({ "packages": [{ "id": "p1", "version": "21.0.5+11" }] })),
    );
    assert_eq!(asked["method"], "listRemote");
    assert_eq!(asked["args"], json!({ "version": "21" }));
    // The node provider is not asked; this one answers something unreadable.
    let asked = ide.answer("extensions/call", Ok(json!({ "nothing": true })));
    assert_eq!(asked["plugin"], "org.example.odd");

    let answer = ide.next();
    let result = &answer["result"];
    assert_eq!(
        result["packages"],
        json!([{ "id": "p1", "version": "21.0.5+11",
                 "provider": { "plugin": "org.example.jvm", "id": "jdk" } }])
    );
    assert_eq!(
        result["problems"][0]["error"]["code"],
        "toolchains.provider-invalid"
    );

    // Resolving goes to the package's provider.
    ide.send(&RpcMessage::request(
        2,
        "plugin/uiRequest",
        json!({
            "caller": { "window": "main" },
            "method": "toolchains/resolve",
            "params": { "provider": { "plugin": "org.example.jvm", "id": "jdk" }, "package": "p1" },
        }),
    ));
    let asked = ide.answer(
        "extensions/call",
        Ok(json!({ "url": "https://example.com/p1" })),
    );
    assert_eq!(asked["method"], "resolve");
    assert_eq!(asked["args"], json!({ "id": "p1" }));
    assert_eq!(ide.next()["result"]["url"], "https://example.com/p1");
    ide.finish();
}

#[test]
fn the_registry_answers_while_providers_are_asked() {
    let data = tempfile::tempdir().expect("data");
    let (input, mut to_plugin) = std::io::pipe().expect("pipe");
    let (from_plugin, output) = std::io::pipe().expect("pipe");
    let plugin = ToolchainsPlugin::with_data(Some(data.path().to_path_buf()));
    let served =
        std::thread::spawn(move || serve_on(std::io::BufReader::new(input), output, plugin));
    let mut from_plugin = std::io::BufReader::new(from_plugin);
    let mut next = || {
        let frame = read_frame(&mut from_plugin)
            .expect("read")
            .expect("a message");
        RpcMessage::decode(&frame).expect("message").to_json()
    };
    let ui = |id: i64, method: &str| {
        let params = json!({ "caller": { "window": "main" }, "method": method, "params": {} });
        RpcMessage::request(id, "plugin/uiRequest", params).encode()
    };
    // The providers are asked of the IDE, which takes its time answering.
    write_frame(&mut to_plugin, &ui(1, "toolchains/providers")).expect("send");
    assert_eq!(next()["method"], "extensions/list");
    write_frame(&mut to_plugin, &ui(2, "toolchains/list")).expect("send");
    let listed = next();
    assert_eq!(listed["id"], 2, "{listed}");
    assert_eq!(listed["result"], json!([]), "{listed}");
    drop(to_plugin);
    served.join().expect("join").expect("served");
}

#[test]
fn other_plugins_read_the_toolchains_and_what_a_project_was_given() {
    let data = tempfile::tempdir().expect("data");
    let home = data.path().join("jdk-21");
    std::fs::create_dir(&home).expect("home");
    let plugin = ToolchainsPlugin::with_data(Some(data.path().to_path_buf()));
    let toolchain = serde_json::from_value(json!({
        "kind": "jdk", "vendor": "temurin", "version": "21.0.5+11", "arch": "any",
        "home": home, "source": { "type": "manual" }
    }))
    .expect("toolchain");
    let registry = plugin.registry().expect("registry");
    let added = registry.add(toolchain).expect("add");
    registry.bind("/work/app", &added.id).expect("bind");
    let call = |method: &str, args: Value| {
        plugin.serve(&devforge_process_sdk::ServiceCall {
            implementation: super::REGISTRY_IMPLEMENTATION.into(),
            method: method.into(),
            args,
            caller: devforge_process_sdk::ServiceCaller {
                plugin: "org.example.other".into(),
                dir: data.path().to_path_buf(),
            },
        })
    };

    let listed = call("list", json!({ "kind": "jdk" })).expect("list");
    assert_eq!(listed[0]["home"], json!(home));
    assert_eq!(listed[0]["missing"], false);
    let bound = call("bound", json!({ "project": "/work/app", "kind": "jdk" })).expect("bound");
    assert_eq!(bound["id"], json!(added.id));
    let none = call("bound", json!({ "project": "/work/other", "kind": "jdk" })).expect("none");
    assert_eq!(none, Value::Null);
    let code = |method: &str| {
        call(method, json!({}))
            .expect_err("unsupported")
            .code()
            .to_string()
    };
    assert_eq!(code("add"), "toolchains.service-method");
}
