use super::*;

const TEST: &str = "<?php\nnamespace Shop;\n\nclass OrderTest extends TestCase\n{\n    public function testTotal(): void {}\n\n    #[Test]\n    public function it_adds(): void {}\n\n    private function testNot(): void {}\n}\n";

fn strings(value: &Value) -> Vec<String> {
    serde_json::from_value(value.clone()).expect("strings")
}

#[test]
fn tests_have_a_place_each_and_are_run_by_name() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    let path = project.join("tests/OrderTest.php");
    std::fs::create_dir_all(project.join("vendor/bin")).expect("folder");
    std::fs::create_dir_all(project.join("tests")).expect("folder");
    std::fs::write(project.join("vendor/bin/phpunit"), "").expect("written");
    std::fs::write(&path, TEST).expect("written");

    let places = test_places(&path, TEST);
    let lines: Vec<_> = places
        .iter()
        .map(|p| (p["line"].clone(), p["name"].clone()))
        .collect();
    let expected = [(3, "OrderTest"), (5, "testTotal"), (8, "it_adds")];
    assert_eq!(
        lines,
        expected.map(|(line, name)| (json!(line), json!(name)))
    );
    let found = locate(&places[2]["location"]).expect("found");
    assert_eq!(found["line"], 9);

    let made = produce_test(project, &path, TEST, 8).expect("made");
    assert_eq!(
        made["options"],
        json!({ "file": "tests/OrderTest.php", "test": "it_adds" })
    );
    let options: TestOptions = serde_json::from_value(made["options"].clone()).expect("options");
    let (php, own) = (Path::new("php"), Path::new("own"));
    let launch = tests(project, &options, &[], php, own).expect("launch");
    let args = strings(&launch["args"]);
    assert_eq!(args[4..6], ["--teamcity", "--filter"]);
    assert_eq!(args[6], "/::it_adds( with data set .*)?$/");
    assert_eq!(args[7], path.display().to_string());

    let only = ["\\Shop\\OrderTest::testTotal".to_string()];
    let again = strings(&tests(project, &options, &only, php, own).expect("launch")["args"]);
    assert_eq!(
        again[6],
        "/^Shop\\\\OrderTest::testTotal( with data set .*)?$/"
    );
    assert_eq!(again.len(), 7);
}

#[test]
fn a_missing_phpunit_and_a_bad_variable_are_told() {
    let dir = tempfile::tempdir().expect("dir");
    let options = TestOptions {
        phpunit: "no/phpunit".into(),
        ..TestOptions::default()
    };
    let error = tests(
        dir.path(),
        &options,
        &[],
        Path::new("php"),
        Path::new("own"),
    );
    assert_eq!(
        error.expect_err("missing").code().to_string(),
        "php.program-not-found"
    );
    let options = ScriptOptions {
        environment: vec!["A".into()],
        ..ScriptOptions::default()
    };
    let error = script(dir.path(), &options, Path::new("php")).expect_err("invalid");
    assert_eq!(error.code().to_string(), "php.environment-invalid");
}

#[test]
fn a_folder_is_served() {
    let options = ServerOptions {
        folder: "public".into(),
        router: "router.php".into(),
        ..ServerOptions::default()
    };
    let project = Path::new("work");
    let launch = server(project, &options, Path::new("php")).expect("launch");
    let folder = project.join("public").display().to_string();
    let router = project.join("router.php").display().to_string();
    assert_eq!(
        strings(&launch["args"]),
        ["-S", "localhost:8000", "-t", &folder, &router]
    );
}

fn folder(project: &Path, path: &str, files: &[&str]) -> TestFolder {
    TestFolder {
        project: project.to_path_buf(),
        path: project.join(path),
        files: files.iter().map(|file| project.join(file)).collect(),
    }
}

#[test]
fn a_folder_of_tests_is_run() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    std::fs::create_dir_all(project.join("tests/unit")).expect("folder");
    std::fs::write(project.join("tests/unit/OrderTest.php"), TEST).expect("written");
    std::fs::write(project.join("tests/Not.php"), "<?php\n").expect("written");
    let made = produce_folder(&folder(
        project,
        "tests",
        &["tests/Not.php", "tests/unit/OrderTest.php"],
    ));
    assert_eq!(
        made,
        Some(json!({ "name": "tests", "options": { "file": "tests" } }))
    );
    assert_eq!(
        produce_folder(&folder(project, "tests", &["tests/Not.php"])),
        None
    );
}
