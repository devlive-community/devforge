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
