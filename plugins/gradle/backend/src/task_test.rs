use std::path::Path;

use devforge_process_sdk::roots::Nested;
use serde_json::json;

use super::*;

fn options(tasks: &str) -> Options {
    Options {
        tasks: tasks.to_string(),
        ..Options::default()
    }
}

#[test]
fn words_keep_quoted_spaces() {
    assert_eq!(
        words(r#"test --tests "a b" -x 'c d'"#).expect("words"),
        ["test", "--tests", "a b", "-x", "c d"]
    );
    assert_eq!(
        words("build \"open").expect_err("unclosed").code(),
        "gradle.tasks-unclosed"
    );
}

#[test]
fn arguments_put_the_options_before_the_tasks() {
    let mut options = options("clean build --info");
    options.offline = true;
    options.properties = vec!["env=dev".into(), "flag".into()];
    options.system_properties = vec!["a.b=c d".into()];
    assert_eq!(
        arguments(&options).expect("arguments"),
        [
            "--offline",
            "-Penv=dev",
            "-Pflag",
            "-Da.b=c d",
            "clean",
            "build",
            "--info"
        ]
    );
}

#[test]
fn arguments_need_a_task_and_good_properties() {
    assert_eq!(
        arguments(&options("  ")).expect_err("none").code(),
        "gradle.no-tasks"
    );
    let mut bad = options("build");
    bad.properties = vec!["=x".into()];
    assert_eq!(
        arguments(&bad).expect_err("bad").code(),
        "gradle.property-invalid"
    );
}

#[test]
fn the_wrapper_is_found_above_the_working_folder() {
    let temp = tempfile::tempdir().expect("temp");
    let project = temp.path();
    let name = if cfg!(windows) {
        "gradlew.bat"
    } else {
        "gradlew"
    };
    std::fs::create_dir_all(project.join("gradle/wrapper")).expect("wrapper");
    std::fs::write(project.join("gradle/wrapper/gradle-wrapper.properties"), "").expect("props");
    std::fs::create_dir_all(project.join("app")).expect("app");
    assert_eq!(wrapper(project, &project.join("app")), None);
    std::fs::write(project.join(name), "").expect("script");
    assert_eq!(
        wrapper(project, &project.join("app")),
        Some(project.join(name))
    );
    let found = gradle(project, &project.join("app"), &options("build"), || None).expect("gradle");
    assert_eq!(found, project.join(name));
}

#[test]
fn a_named_home_comes_first_and_must_hold_gradle() {
    let temp = tempfile::tempdir().expect("temp");
    let home = temp.path().join("gradle-8.10");
    let mut named = options("build");
    named.gradle_home = home.display().to_string();
    assert_eq!(
        gradle(temp.path(), temp.path(), &named, || None)
            .expect_err("missing")
            .code(),
        "gradle.home-invalid"
    );
    std::fs::create_dir_all(home.join("bin")).expect("bin");
    std::fs::write(home.join("bin").join(crate::detect::GRADLE), "").expect("launcher");
    assert_eq!(
        gradle(temp.path(), temp.path(), &named, || None).expect("gradle"),
        home.join("bin").join(crate::detect::GRADLE)
    );
}

#[test]
fn without_a_wrapper_the_gradle_found_runs() {
    let temp = tempfile::tempdir().expect("temp");
    let found = temp.path().join("bin/gradle");
    let chosen = gradle(temp.path(), temp.path(), &options("build"), || {
        Some(found.clone())
    })
    .expect("gradle");
    assert_eq!(chosen, found);
    assert_eq!(
        gradle(temp.path(), temp.path(), &options("build"), || None)
            .expect_err("none")
            .code(),
        "gradle.not-installed"
    );
}

#[test]
fn the_working_folder_is_the_only_build_below_the_project() {
    let temp = tempfile::tempdir().expect("temp");
    let project = temp.path();
    std::fs::create_dir_all(project.join("server")).expect("server");
    std::fs::write(project.join("server/build.gradle"), "").expect("build");
    let nested = Nested::default();
    assert_eq!(
        working_folder(project, &options("build"), nested),
        project.join("server")
    );
    let mut named = options("build");
    named.working_directory = "other".into();
    assert_eq!(
        working_folder(project, &named, nested),
        project.join("other")
    );
}

#[test]
fn the_answer_sets_the_jdk_and_the_environment() {
    let mut options = options("build");
    options.environment = vec!["A=1".into()];
    let gradle = Path::new("/g/bin/gradle");
    let folder = Path::new("/w");
    let answer = answer(&options, gradle, folder, Some(Path::new("/jdk"))).expect("answer");
    assert_eq!(answer["args"], json!(["build"]));
    assert_eq!(answer["env"]["A"], "1");
    assert_eq!(answer["env"]["JAVA_HOME"], json!(Path::new("/jdk")));
    assert_eq!(answer["cwd"], json!(folder));
    options.jdk = "/named".into();
    let answer = super::answer(&options, gradle, folder, Some(Path::new("/jdk"))).expect("answer");
    assert_eq!(answer["env"]["JAVA_HOME"], json!(Path::new("/named")));
    options.environment = vec!["broken".into()];
    assert_eq!(
        super::answer(&options, gradle, folder, None)
            .expect_err("bad")
            .code(),
        "gradle.environment-invalid"
    );
}

#[test]
fn the_window_runs_a_task_of_a_build_in_its_folder() {
    let project = Path::new("/w");
    let configuration = from_window(project, &project.join("server"), ":app:test", true);
    assert_eq!(configuration["name"], "server [:app:test]");
    assert_eq!(configuration["type"], TYPE);
    assert_eq!(configuration["options"]["tasks"], ":app:test");
    assert_eq!(configuration["options"]["workingDirectory"], "server");
    assert_eq!(configuration["options"]["offline"], true);
}

#[test]
fn a_project_is_compiled_from_its_build() {
    let roots = [PathBuf::from("/p/api")];
    let made = build(&roots, ":core", Path::new("/p/api/core"), true);
    assert_eq!(made.working_directory, "/p/api");
    assert_eq!(
        arguments(&made).expect("arguments"),
        ["-q", ":core:testClasses"]
    );
    let made = build(&roots, ":", Path::new("/p/api"), false);
    assert_eq!(arguments(&made).expect("arguments"), ["-q", ":classes"]);
}

#[test]
fn a_whole_build_is_built_rebuilt_and_cleaned() {
    let args = |action, offline| {
        let made = make(Path::new("/p"), action, offline).expect("made");
        assert_eq!(made.working_directory, "/p");
        arguments(&made).expect("arguments")
    };
    assert_eq!(args("build", false), ["classes", "testClasses"]);
    assert_eq!(args("rebuild", false), ["clean", "classes", "testClasses"]);
    assert_eq!(args("clean", true), ["--offline", "clean"]);
    assert!(make(Path::new("/p"), "deploy", false).is_none());
}
