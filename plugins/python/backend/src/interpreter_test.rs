use std::fs;

use super::*;

fn put(path: &Path) {
    fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    fs::write(path, "").expect("write");
}

#[test]
fn the_nearest_environment_is_used() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    let api = project.join("api");
    fs::create_dir_all(&api).expect("folder");
    let none = |_: &str| None;
    let path = |name: &str| (name == "python3").then(|| PathBuf::from("/usr/bin/python3"));

    let error = choose(project, &api, "", &none).expect_err("none");
    assert_eq!(error.code(), "python.interpreter-missing");
    assert_eq!(
        choose(project, &api, "", &path).expect("path"),
        Path::new("/usr/bin/python3")
    );

    for environment in [project.join("venv"), api.join(".venv")] {
        put(&environment.join("pyvenv.cfg"));
        put(&program(&environment));
        assert_eq!(
            choose(project, &api, "", &path).expect("venv"),
            program(&environment)
        );
    }
    assert_eq!(
        choose(project, project, "", &path).expect("venv"),
        program(&project.join("venv"))
    );
    // Not one above the project.
    assert_eq!(
        environment(&project.join("other"), &project.join("other")),
        None
    );

    let own = program(Path::new("venv")).display().to_string();
    assert_eq!(
        choose(project, &api, &own, &none).expect("own"),
        program(&project.join("venv"))
    );
    let error = choose(project, &api, "gone/python", &path).expect_err("gone");
    assert_eq!(error.code(), "python.interpreter-not-found");
}

#[test]
fn an_interpreter_tells_what_it_has() {
    let Some(python) = installed(&on_path) else {
        return;
    };
    let has = ask(&python).expect("answer");
    assert_eq!(has.version.0, 3);
    let error = ask(Path::new("/no/python")).expect_err("missing");
    assert_eq!(error.code(), "python.interpreter-failed");
}
