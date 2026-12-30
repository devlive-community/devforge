use super::*;

#[test]
fn a_file_is_run_by_the_plugins_own_program() {
    let options = Options {
        file: "hello.kt".into(),
        arguments: vec!["one".into()],
        ..Options::default()
    };
    let (kotlinc, java) = (Path::new("/k/bin/kotlinc"), Path::new("/j/bin/java"));
    let launch = launch(Path::new("/work"), options, kotlinc, java).expect("launch");
    assert_eq!(launch["args"], json!([COMMAND]));
    assert_eq!(launch["env"]["JAVA_HOME"], "/j");
    let job: Job = serde_json::from_str(launch["env"][JOB].as_str().expect("job")).expect("job");
    assert_eq!(job.file, Path::new("/work").join("hello.kt"));
    assert_eq!(job.arguments, ["one"]);
}

#[test]
fn a_project_with_a_build_file_is_built() {
    let dir = tempfile::tempdir().expect("dir");
    assert!(!built(dir.path()));
    std::fs::write(dir.path().join("build.gradle.kts"), "").expect("file");
    assert!(built(dir.path()));
}
