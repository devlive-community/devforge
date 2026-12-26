use std::fs;
use std::path::PathBuf;

use super::{RUNNER_JAR, TestPlugin};

#[test]
fn a_run_adds_the_launcher_and_the_runner() {
    let dir = tempfile::tempdir().expect("dir");
    let package = dir.path().join("plugin");
    let home = dir.path().join("home");
    let runner = package.join(RUNNER_JAR);
    let plugin = TestPlugin::with_dirs(Some(package.clone()), None, Some(home.clone()));
    let tests = vec![
        PathBuf::from("/c"),
        PathBuf::from("/m2/junit-platform-engine-1.10.2.jar"),
    ];

    let none = plugin
        .classpath(None, vec!["/c".into(), "/m2/guava-33.0.jar".into()])
        .expect_err("no junit");
    assert_eq!(none.code(), "java-test.no-junit-platform");
    let unresolved = plugin
        .classpath(None, vec![PathBuf::from("/c")])
        .expect_err("no libraries");
    assert_eq!(unresolved.code(), "java-test.no-libraries");
    let missing = plugin
        .classpath(None, tests.clone())
        .expect_err("no launcher");
    assert_eq!(missing.code(), "java-test.launcher-missing");

    let launcher = home.join(".m2/repository/org/junit/platform/junit-platform-launcher/1.10.2/junit-platform-launcher-1.10.2.jar");
    fs::create_dir_all(launcher.parent().expect("parent")).expect("dir");
    fs::write(&launcher, "jar").expect("jar");
    let no_runner = plugin
        .classpath(None, tests.clone())
        .expect_err("no runner");
    assert_eq!(no_runner.code(), "java-test.runner-missing");

    fs::create_dir_all(runner.parent().expect("parent")).expect("dir");
    fs::write(&runner, "jar").expect("jar");
    let mut expected = tests.clone();
    expected.extend([launcher, runner.clone()]);
    assert_eq!(plugin.classpath(None, tests).expect("classpath"), expected);

    let with_launcher = vec![
        PathBuf::from("/m2/junit-platform-engine-1.10.2.jar"),
        PathBuf::from("/m2/junit-platform-launcher-1.10.2.jar"),
    ];
    let mut expected = with_launcher.clone();
    expected.push(runner);
    assert_eq!(
        plugin.classpath(None, with_launcher).expect("own launcher"),
        expected
    );
}

#[test]
fn junit_4_alone_brings_what_runs_it_on_the_platform() {
    let dir = tempfile::tempdir().expect("dir");
    let (package, home) = (dir.path().join("plugin"), dir.path().join("home"));
    let runner = package.join(RUNNER_JAR);
    let mut jars = vec![runner];
    for (artifact, version) in crate::launcher::VINTAGE {
        let folder = home.join(".m2/repository").join(artifact.group);
        let folder = folder.join(artifact.name).join(version);
        jars.push(folder.join(artifact.file_name(version)));
    }
    for jar in &jars {
        fs::create_dir_all(jar.parent().expect("parent")).expect("dir");
        fs::write(jar, "jar").expect("jar");
    }
    let plugin = TestPlugin::with_dirs(Some(package), None, Some(home));
    let tests = vec![PathBuf::from("/c"), PathBuf::from("/m2/junit-4.13.2.jar")];
    let mut expected = tests.clone();
    jars.rotate_left(1);
    expected.extend(jars);
    assert_eq!(plugin.classpath(None, tests).expect("classpath"), expected);
    let old = plugin
        .classpath(None, vec!["/m2/junit-4.11.jar".into()])
        .expect_err("too old");
    assert_eq!(old.code(), "java-test.junit-too-old");
}
