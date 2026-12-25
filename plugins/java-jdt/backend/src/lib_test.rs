use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_base::Error;
use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::{Value, json};

use super::JdtPlugin;
use crate::launch::Prepared;

#[derive(Clone, Default)]
struct Sink(Arc<Mutex<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("sink").extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The answer to `launch` for `/work/app`; the IDE answers nothing the plugin asks.
fn launch(plugin: JdtPlugin) -> Value {
    let mut input = Vec::new();
    let params = json!({ "implementation": "jdtls", "method": "launch",
                         "args": { "project": "/work/app", "server": "jdtls" } });
    let request = RpcMessage::request(1, "plugin/callExtension", params);
    write_frame(&mut input, &request.encode()).expect("frame");
    let sink = Sink::default();
    serve_on(Cursor::new(input), sink.clone(), plugin).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let mut reader = Cursor::new(bytes);
    // What the plugin asks may come first, and has ids of its own that may be the same.
    while let Some(frame) = read_frame(&mut reader).expect("frame") {
        let message = RpcMessage::decode(&frame).expect("message").to_json();
        if message["id"] == json!(1) && message["method"].is_null() {
            return message;
        }
    }
    panic!("no answer")
}

#[test]
fn without_a_data_folder_nothing_starts() {
    let answer = launch(JdtPlugin::with_data(None));
    assert_eq!(
        answer["error"]["data"]["code"],
        json!("jdt.no-data"),
        "{answer}"
    );
}

#[test]
fn a_prepared_server_starts_at_once_and_a_failure_is_told_once() {
    let temp = tempfile::tempdir().expect("temp");
    let server = temp.path().join("server/plugins");
    std::fs::create_dir_all(&server).expect("plugins");
    std::fs::write(server.join("org.eclipse.equinox.launcher_1.8.0.jar"), "").expect("jar");
    let plugin = JdtPlugin::with_data(Some(temp.path().join("data")));
    plugin.lock().failed = Some(Error::new("download.failed"));
    let failed = launch(plugin.clone());
    assert_eq!(
        failed["error"]["data"]["code"],
        json!("download.failed"),
        "{failed}"
    );
    // The next one prepares again.
    let waiting = launch(plugin.clone());
    assert_eq!(waiting["result"], json!({ "waiting": true }), "{waiting}");
    // Without an IDE to answer, preparing fails at once and is told to the next one.
    let start = std::time::Instant::now();
    while plugin.lock().preparing {
        assert!(start.elapsed().as_secs() < 10, "still preparing");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(plugin.lock().waiting.is_empty());
    assert!(plugin.lock().failed.take().is_some());
    // A retry starts its server once preparing succeeds.
    assert!(
        plugin
            .lock()
            .failed_projects
            .contains(std::path::Path::new("/work/app"))
    );

    if crate::launch::config_name().is_none() {
        return;
    }
    plugin.lock().prepared = Some(Prepared {
        server: temp.path().join("server"),
        version: "1.64.0".into(),
        java: temp.path().join("java"),
        bundles: Vec::new(),
    });
    let started = launch(plugin.clone());
    let result = &started["result"];
    assert_eq!(
        result["command"],
        json!(temp.path().join("java")),
        "{started}"
    );
    assert_eq!(
        result["settings"]["java"]["import"]["maven"]["enabled"],
        json!(false)
    );
    assert!(
        plugin
            .lock()
            .launched
            .contains(std::path::Path::new("/work/app"))
    );
}

#[test]
fn a_command_is_answered_while_a_launch_waits_for_the_ide() {
    let temp = tempfile::tempdir().expect("temp");
    let (input, mut to_plugin) = std::io::pipe().expect("pipe");
    let (from_plugin, output) = std::io::pipe().expect("pipe");
    let plugin = JdtPlugin::with_data(Some(temp.path().to_path_buf()));
    let served =
        std::thread::spawn(move || serve_on(std::io::BufReader::new(input), output, plugin));
    let mut from_plugin = std::io::BufReader::new(from_plugin);
    let mut next = || {
        let frame = read_frame(&mut from_plugin)
            .expect("read")
            .expect("a message");
        RpcMessage::decode(&frame).expect("message")
    };
    let launch = json!({ "implementation": "jdtls", "method": "launch",
                         "args": { "project": "/work/app", "server": "jdtls" } });
    let request = RpcMessage::request(1, "plugin/callExtension", launch);
    write_frame(&mut to_plugin, &request.encode()).expect("send");
    // The launch asks the IDE for the bundles, which takes its time answering.
    let RpcMessage::Request { method, .. } = next() else {
        panic!("expected the plugin to ask the IDE");
    };
    assert_eq!(method, "extensions/list");
    let execute = json!({
        "implementation": super::COMMANDS_IMPLEMENTATION,
        "method": "execute",
        "args": {},
        "caller": { "plugin": "a.b.c", "dir": "/plugins/a.b.c" },
    });
    let request = RpcMessage::request(2, "plugin/callService", execute);
    write_frame(&mut to_plugin, &request.encode()).expect("send");
    let answer = next().to_json();
    assert_eq!(answer["id"], 2, "{answer}");
    assert_eq!(
        answer["error"]["data"]["code"], "plugin.params.invalid",
        "{answer}"
    );
    // The IDE goes away: the waiting launch ends too.
    drop(to_plugin);
    served.join().expect("join").expect("served");
}
