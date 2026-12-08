use std::path::PathBuf;

use super::JvmBridgePlugin;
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
    let home = temp.path().join("runtime/jdk-21-jre");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::write(home.join("bin").join(JAVA), "").expect("java");
    let runtime = Runtime {
        name: "jdk-21.0.13.1+2".into(),
        version: "21.0.13.1+2".into(),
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
fn a_sidecar_needs_the_runtime_and_the_jar() {
    let empty = JvmBridgePlugin::with_dirs(None, None);
    assert_eq!(
        empty.sidecar("test", &[]).expect_err("no runtime").code(),
        "bridge.runtime-missing"
    );

    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("runtime/jdk-21-jre");
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::write(home.join("bin").join(JAVA), "").expect("java");
    let runtime = Runtime {
        name: "jdk-21.0.13.1+2".into(),
        version: "21.0.13.1+2".into(),
        home: home.clone(),
        java: home.join("bin").join(JAVA),
    };
    std::fs::write(
        temp.path().join("runtime/current.json"),
        serde_json::to_string(&runtime).expect("json"),
    )
    .expect("write");
    let package = temp.path().join("package");
    let plugin = JvmBridgePlugin::with_dirs(Some(temp.path().to_path_buf()), Some(package.clone()));
    let error = plugin.sidecar("test", &[]).expect_err("no jar");
    assert_eq!(error.code(), "bridge.sidecar-missing");
}
