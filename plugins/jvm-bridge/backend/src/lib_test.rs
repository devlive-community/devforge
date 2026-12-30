use std::io::Write as _;
use std::path::PathBuf;

use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
use serde_json::json;

use super::{JvmBridgePlugin, NOTICE, Need, State};
use crate::local::LocalJava;
use crate::runtime::{JAVA, Runtime};

#[test]
fn without_a_data_folder_there_is_no_runtime() {
    let plugin = JvmBridgePlugin::with_data(None);
    assert_eq!(plugin.installed(), None);
    assert_eq!(
        plugin.wait(&Need::default()).expect_err("nothing").code(),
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
    assert_eq!(plugin.wait(&Need::default()).expect("in use"), runtime);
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
fn only_the_projects_that_need_a_runtime_are_asked_about_it() {
    let plugin = JvmBridgePlugin::with_dirs(None, None);
    let java = LocalJava {
        home: "/jdk".into(),
        java: "/jdk/bin/java".into(),
        version: "25.0.1".into(),
        feature: 25,
        product: "Ours".into(),
    };
    *plugin.shared.state.lock().expect("state") = State::Asking(java);
    let caller = json!({ "plugin": "gradle", "dir": "/gradle" });
    let mut input = Vec::new();
    for (id, project) in [(1, "/shop/android"), (2, "/shop/android"), (3, "/shop/web")] {
        let params = json!({ "implementation": "runtime", "method": "get", "caller": caller,
            "args": { "key": "import", "project": project } });
        let message = RpcMessage::request(id, "plugin/callService", params);
        write_frame(&mut input, &message.encode()).expect("frame");
    }
    let dismissed = json!({ "topic": "platform.notice.dismissed", "event": { "id": NOTICE } });
    let (rest, output) = std::io::pipe().expect("pipe");
    let (mut say, hear) = std::io::pipe().map(|(from, to)| (to, from)).expect("pipe");
    say.write_all(&input).expect("asked");
    let served =
        std::thread::spawn(move || serve_on(std::io::BufReader::new(hear), output, plugin));

    let mut rest = std::io::BufReader::new(rest);
    let (mut asked, mut waiting, mut refused) = (Vec::new(), 0, 0);
    let mut cleared = Vec::new();
    while let Some(frame) = read_frame(&mut rest).expect("read") {
        let message = RpcMessage::decode(&frame).expect("message").to_json();
        let params = &message["params"];
        let project = params["project"].as_str().unwrap_or("all").to_string();
        match message["method"].as_str() {
            Some("ui/notice") => asked.push(project),
            Some("ui/clearNotice") => cleared.push(project),
            Some("services/note") => {
                assert_eq!(params["data"]["data"]["text"], "waiting.choice");
                waiting += 1;
                if waiting == 3 {
                    let event = RpcMessage::notification("plugin/handleEvent", dismissed.clone());
                    write_frame(&mut say, &event.encode()).expect("frame");
                }
            }
            _ if message["error"].is_object() => {
                refused += 1;
                if refused == 3 {
                    break;
                }
            }
            _ => {}
        }
    }
    drop(say);
    asked.sort();
    assert_eq!(asked, ["/shop/android", "/shop/web"]);
    assert_eq!(cleared, asked);
    served.join().expect("thread").expect("served");
}
