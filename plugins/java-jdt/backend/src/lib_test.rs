use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use devforge_base::Error;
use devforge_process_sdk::{RpcMessage, read_frame, serve_serial_on, write_frame};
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
    serve_serial_on(Cursor::new(input), sink.clone(), plugin).expect("served");
    let bytes = sink.0.lock().expect("sink").clone();
    let mut reader = Cursor::new(bytes);
    // Notifications the plugin sent come first; the answer has the request's id.
    while let Some(frame) = read_frame(&mut reader).expect("frame") {
        let message = RpcMessage::decode(&frame).expect("message").to_json();
        if message["id"] == json!(1) {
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
