use std::path::{Path, PathBuf};

use serde_json::json;

use super::{QualityPlugin, step};
use crate::tools::tool;

#[test]
fn the_runner_is_told_the_tool_and_its_job() {
    let pmd = tool("pmd").expect("tool");
    let jars = [PathBuf::from("/a/runner.jar"), PathBuf::from("/b/pmd.jar")];
    let made = step(
        "/java",
        &jars,
        pmd,
        Path::new("/data/job.txt"),
        Path::new("/p"),
    );
    let made = made.expect("step");
    assert_eq!(
        (&made["command"], &made["cwd"]),
        (&json!("/java"), &json!("/p"))
    );
    let args = made["args"].as_array().expect("args");
    assert_eq!(
        args[args.len() - 4..],
        [
            json!("org.devlive.devforge.quality.Main"),
            json!("pmd"),
            json!("PMD 7.30.0"),
            json!("/data/job.txt"),
        ]
    );
}

#[test]
fn each_project_has_its_own_job_for_a_tool() {
    let data = tempfile::tempdir().expect("temp");
    let plugin = QualityPlugin {
        data: Some(data.path().to_path_buf()),
        ..QualityPlugin::default()
    };
    let pmd = tool("pmd").expect("tool");
    let one = plugin.write_job(pmd, Path::new("/one"), "1").expect("job");
    let two = plugin.write_job(pmd, Path::new("/two"), "2").expect("job");
    assert_ne!(one, two);
    assert_eq!(std::fs::read_to_string(one).expect("read"), "1");
    assert_eq!(plugin.local_jars(pmd), None);
}
