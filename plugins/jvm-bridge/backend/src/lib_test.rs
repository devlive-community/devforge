use std::path::PathBuf;

use devforge_process_sdk::{PROJECT_OPENED, RpcMessage, read_frame, serve_on, write_frame};
use serde_json::json;

use super::{JvmBridgePlugin, State};
use crate::local::LocalJava;
use crate::runtime::{JAVA, Runtime};

#[test]
fn without_a_data_folder_there_is_no_runtime() {
    let plugin = JvmBridgePlugin::with_data(None);
    assert_eq!(plugin.installed(), None);
    assert_eq!(
        plugin.wait().expect_err("nothing").code(),
        "bridge.runtime-invalid"
    );
}

#[test]
fn the_recorded_runtime_is_the_one_in_use() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("runtime/jdk-25-jre");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::write(home.join("bin").join(JAVA), "").expect("java");
    let javac = if cfg!(windows) { "javac.exe" } else { "javac" };
    std::fs::write(home.join("bin").join(javac), "").expect("javac");
    let runtime = Runtime {
        name: "jdk-25.0.2.1+4".into(),
        version: "25.0.2.1+4".into(),
        home: home.clone(),
        java: home.join("bin").join(JAVA),
    };
    std::fs::write(
        temp.path().join("runtime/current.json"),
        serde_json::to_string(&runtime).expect("json"),
    )
    .expect("write");
    let plugin = JvmBridgePlugin::with_data(Some(PathBuf::from(temp.path())));
    assert_eq!(plugin.installed(), Some(runtime.clone()));
    assert_eq!(plugin.wait().expect("in use"), runtime);
}

#[test]
fn a_sidecar_needs_the_jar() {
    let runtime = Runtime {
        name: "jdk-25.0.2.1+4".into(),
        version: "25.0.2.1+4".into(),
        home: PathBuf::from("/jdk-25"),
        java: PathBuf::from("/jdk-25/bin/java"),
    };
    // The runtime is the caller's: that none is in use (any more) does not matter.
    let plugin = JvmBridgePlugin::with_dirs(None, Some(PathBuf::from("/nowhere")));
    let error = plugin
        .sidecar(&runtime, "test", &[], &[])
        .expect_err("no jar");
    assert_eq!(error.code(), "bridge.sidecar-missing");
}

#[test]
fn only_windows_with_java_are_asked_which_runtime_to_use() {
    let temp = tempfile::tempdir().expect("temp");
    for file in ["java/src/Main.java", "python/main.py"] {
        let file = temp.path().join(file);
        std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
        std::fs::write(file, "").expect("write");
    }
    let plugin = JvmBridgePlugin::with_dirs(None, None);
    let java = LocalJava {
        home: "/jdk".into(),
        java: "/jdk/bin/java".into(),
        version: "25.0.1".into(),
        feature: 25,
        product: "Ours".into(),
    };
    *plugin.shared.state.lock().expect("state") = State::Asking(java);

    let mut input = Vec::new();
    let mut tell = |topic: &str, event: serde_json::Value| {
        let params = json!({ "topic": topic, "event": event });
        let message = RpcMessage::notification("plugin/handleEvent", params);
        write_frame(&mut input, &message.encode()).expect("frame");
    };
    let shows = |window: &str, project: &str| json!({ "window": window, "project": temp.path().join(project) });
    tell(PROJECT_OPENED, shows("one", "python"));
    tell(PROJECT_OPENED, shows("two", "java"));
    tell(PROJECT_OPENED, shows("two", "python"));
    let (rest, output) = std::io::pipe().expect("pipe");
    serve_on(std::io::Cursor::new(input), output, plugin).expect("served");

    let mut rest = std::io::BufReader::new(rest);
    let mut said = Vec::new();
    while let Some(frame) = read_frame(&mut rest).expect("read") {
        let message = RpcMessage::decode(&frame).expect("message").to_json();
        if let Some(method) = message["method"].as_str() {
            let window = message["params"]["window"].as_str().unwrap_or("all");
            said.push(format!("{method} {window}"));
        }
    }
    let expected = ["ui/clearNotice all", "ui/notice two", "ui/clearNotice two"];
    assert_eq!(said, expected);
}
