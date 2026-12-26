use super::*;

#[test]
fn a_target_runs_in_the_folder_of_its_makefile() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    std::fs::create_dir(project.join("api")).expect("folder");
    std::fs::write(project.join("api/Makefile"), "a:\nb c:\n").expect("write");
    let path = project.join("api/Makefile");
    let made = produce(Kind::Make, project, &path, "a:\nb c:\n", 1).expect("configuration");
    assert_eq!(
        made,
        json!({ "name": "make b (api)", "options": { "file": "api/Makefile", "target": "b" } })
    );
    let options = Options {
        file: "api/Makefile".into(),
        target: "b".into(),
        arguments: vec!["-j4".into()],
        environment: vec!["MODE=fast=1".into()],
    };
    let find = |name: &str| (name == "gmake").then(|| PathBuf::from("/bin/gmake"));
    let launch = launch(Kind::Make, project, &options, &find).expect("launch");
    assert_eq!(launch["command"], "/bin/gmake");
    assert_eq!(launch["args"], json!(["-f", "Makefile", "b", "-j4"]));
    assert_eq!(launch["cwd"], json!(project.join("api")));
    assert_eq!(launch["env"], json!({ "MODE": "fast=1" }));
}

#[test]
fn what_is_missing_is_named() {
    let dir = tempfile::tempdir().expect("dir");
    let options = Options {
        file: "justfile".into(),
        ..Options::default()
    };
    let failed = launch(Kind::Just, dir.path(), &options, &|_| None).expect_err("no file");
    assert_eq!(failed.code(), "scripts.file-missing");
    std::fs::write(dir.path().join("justfile"), "a:\n").expect("write");
    let failed = launch(Kind::Just, dir.path(), &options, &|_| None).expect_err("no just");
    assert_eq!(failed.code(), "scripts.program-missing");
}

#[test]
fn a_line_that_needs_arguments_is_no_place_to_run() {
    let project = Path::new("/p");
    let path = project.join(".justfile");
    let places = places(Kind::Just, project, &path, "a:\nb x:\nc y='1':\n");
    assert_eq!(
        places,
        [
            json!({ "line": 0, "name": "just a" }),
            json!({ "line": 2, "name": "just c" })
        ]
    );
    let other = Path::new("/p/notes.justfile");
    assert!(super::places(Kind::Just, project, other, "a:\n").is_empty());
}
