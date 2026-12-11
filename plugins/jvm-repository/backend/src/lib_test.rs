use std::fs;
use std::path::Path;

use super::RepositoryPlugin;

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("dir");
    fs::write(path, "").expect("file");
}

#[test]
fn the_index_is_kept_and_built_again_when_asked() {
    let dir = tempfile::tempdir().expect("dir");
    let home = dir.path().join("home");
    let data = dir.path().join("data");
    touch(&home.join(".m2/repository/a/b/1/b-1.jar"));
    let plugin = RepositoryPlugin::with_dirs(Some(home.clone()), Some(data.clone()));
    assert_eq!(plugin.index(false).expect("index").artifacts.len(), 1);
    assert!(data.join("index.json").is_file(), "kept");

    touch(&home.join(".m2/repository/a/c/1/c-1.jar"));
    assert_eq!(
        plugin.index(false).expect("cached").artifacts.len(),
        1,
        "fresh enough"
    );
    let fresh = RepositoryPlugin::with_dirs(Some(home), Some(data));
    assert_eq!(
        fresh.index(false).expect("loaded").artifacts.len(),
        1,
        "read back"
    );
    assert_eq!(fresh.index(true).expect("again").artifacts.len(), 2);

    let lost = RepositoryPlugin::with_dirs(None, None);
    assert_eq!(
        lost.index(false).expect_err("no home").code(),
        "jvm-repository.no-home"
    );
}

#[test]
fn versions_are_answered_while_sources_download() {
    use devforge_process_sdk::{RpcMessage, read_frame, serve_on, write_frame};
    use serde_json::json;

    let home = tempfile::tempdir().expect("home");
    let data = tempfile::tempdir().expect("data");
    touch(
        &home
            .path()
            .join(".m2/repository/org/example/lib/1.0/lib-1.0.jar"),
    );
    let plugin = RepositoryPlugin::with_dirs(
        Some(home.path().to_path_buf()),
        Some(data.path().to_path_buf()),
    );
    let (input, mut to_plugin) = std::io::pipe().expect("pipe");
    let (from_plugin, output) = std::io::pipe().expect("pipe");
    let served =
        std::thread::spawn(move || serve_on(std::io::BufReader::new(input), output, plugin));
    let mut from_plugin = std::io::BufReader::new(from_plugin);
    let mut next = || {
        let frame = read_frame(&mut from_plugin)
            .expect("read")
            .expect("a message");
        RpcMessage::decode(&frame).expect("message").to_json()
    };
    let service = |id: i64, method: &str, args: serde_json::Value| {
        let params = json!({
            "implementation": super::IMPLEMENTATION, "method": method, "args": args,
            "caller": { "plugin": "a.b.c", "dir": "/plugins/a.b.c" },
        });
        RpcMessage::request(id, "plugin/callService", params).encode()
    };
    let wanted = json!({ "group": "org.example", "artifact": "lib", "version": "1.0" });
    let sources = json!({ "artifacts": [wanted], "download": true });
    write_frame(&mut to_plugin, &service(1, "sources", sources)).expect("send");
    // The download asks the IDE, which takes its time answering.
    let mut asked = next();
    while asked["method"] != "net/fetch" {
        asked = next();
    }
    let versions = json!({ "group": "org.example", "artifact": "lib" });
    write_frame(&mut to_plugin, &service(2, "versions", versions)).expect("send");
    let mut answer = next();
    while answer.get("id").is_none() {
        answer = next();
    }
    assert_eq!(answer["id"], 2, "{answer}");
    assert_eq!(
        answer["result"]["versions"][0]["version"], "1.0",
        "{answer}"
    );
    drop(to_plugin);
    served.join().expect("join").expect("served");
}
