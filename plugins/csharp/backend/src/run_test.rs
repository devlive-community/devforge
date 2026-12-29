use super::*;

const TEST: &str = "namespace Shop.Tests;\n\npublic class OrderTests\n{\n    [Fact]\n    public void Total() { }\n\n    [Theory, InlineData(1)]\n    public void Adds(int a) { }\n\n    private void Not() { }\n}\n";

fn strings(value: &Value) -> Vec<String> {
    serde_json::from_value(value.clone()).expect("strings")
}

#[test]
fn tests_have_a_place_each_and_are_run_by_name() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    std::fs::create_dir_all(project.join("tests")).expect("folder");
    std::fs::write(project.join("tests/Shop.Tests.csproj"), "<Project />").expect("written");
    let path = project.join("tests/OrderTests.cs");
    let places = test_places(project, &path, TEST);
    let lines: Vec<_> = places
        .iter()
        .map(|p| (p["line"].clone(), p["name"].clone()))
        .collect();
    let expected = [(2, "OrderTests"), (5, "Total"), (8, "Adds")];
    assert_eq!(
        lines,
        expected.map(|(line, name)| (json!(line), json!(name)))
    );
    let file = read::read(&path, TEST);
    assert_eq!(
        locate(&file, &places[2]["location"]).expect("found")["line"],
        9
    );
    assert_eq!(
        locate(&file, &places[0]["location"]).expect("found")["line"],
        3
    );

    let made = produce_test(project, &path, TEST, 5).expect("made");
    let name = "Shop.Tests.OrderTests.Total";
    let filter = format!("FullyQualifiedName={name}|FullyQualifiedName~{name}\\(");
    let own = "tests/Shop.Tests.csproj";
    assert_eq!(made["options"], json!({ "project": own, "filter": filter }));
    let options: TestOptions = serde_json::from_value(made["options"].clone()).expect("options");
    let launch = |ids: &[String]| {
        let launch = tests(
            project,
            &options,
            ids,
            Path::new("dotnet"),
            Path::new("own"),
        );
        strings(&launch.expect("launch")["args"])
    };
    let args = launch(&[]);
    assert_eq!(args[3], "test");
    assert_eq!(args[5..], ["--filter".to_string(), filter]);
    let again = launch(&["Shop.Tests.OrderTests::Adds(a: 1)".into(), "Shop.A".into()]);
    let adds = "FullyQualifiedName=Shop.Tests.OrderTests.Adds|FullyQualifiedName~Shop.Tests.OrderTests.Adds\\(";
    assert_eq!(again[6], format!("{adds}|FullyQualifiedName~Shop.A."));
}

#[test]
fn a_project_is_run_with_its_arguments() {
    let dir = tempfile::tempdir().expect("dir");
    let project = dir.path();
    std::fs::write(project.join("Shop.csproj"), "<Project />").expect("written");
    let path = project.join("Program.cs");
    let made = produce_program(project, &path, "Console.WriteLine(1);").expect("made");
    assert_eq!(
        made,
        json!({ "name": "Shop", "options": { "project": "Shop.csproj" } })
    );
    let places = program_places(project, &path, "\nConsole.WriteLine(1);");
    assert_eq!(places, [json!({ "line": 1, "name": "Shop" })]);
    assert!(program_places(Path::new("/none"), Path::new("/none/a.cs"), "Run();").is_empty());
    let options = ProgramOptions {
        project: "Shop.csproj".into(),
        arguments: vec!["a b".into()],
        environment: vec!["A=1".into()],
        ..ProgramOptions::default()
    };
    let launch = program(project, &options, Path::new("dotnet")).expect("launch");
    let own = project.join("Shop.csproj").display().to_string();
    assert_eq!(
        strings(&launch["args"]),
        ["run", "--project", &own, "--", "a b"]
    );
    assert_eq!(launch["env"]["A"], "1");
    let gone = ProgramOptions {
        project: "No.csproj".into(),
        ..ProgramOptions::default()
    };
    let error = program(project, &gone, Path::new("dotnet")).expect_err("not there");
    assert_eq!(error.code().to_string(), "csharp.project-not-found");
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
    std::fs::create_dir_all(project.join("tests/orders")).expect("folder");
    std::fs::write(project.join("tests/Shop.Tests.csproj"), "<Project />").expect("written");
    std::fs::write(project.join("tests/orders/OrderTests.cs"), TEST).expect("written");
    let of = |path: &str| {
        produce_folder(&folder(project, path, &["tests/orders/OrderTests.cs"])).expect("tests")
    };
    let own = json!("tests/Shop.Tests.csproj");
    assert_eq!(
        of("tests")["options"],
        json!({ "project": own, "filter": "" })
    );
    assert_eq!(
        of("tests/orders")["options"],
        json!({ "project": own, "filter": "FullyQualifiedName~Shop.Tests.OrderTests." })
    );
}
