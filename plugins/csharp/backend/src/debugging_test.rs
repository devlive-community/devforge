use super::*;

fn strings(all: &[&str]) -> Vec<String> {
    all.iter().map(ToString::to_string).collect()
}

#[test]
fn what_dotnet_run_was_given_is_read() {
    let args = [
        "run",
        "--project",
        "/a/b.csproj",
        "--configuration",
        "Release",
        "--",
        "--project",
    ];
    let asked = Asked {
        project: Some("/a/b.csproj".into()),
        configuration: Some("Release".into()),
        arguments: strings(&["--project"]),
    };
    assert_eq!(Asked::read(&strings(&args)), asked);
    assert_eq!(Asked::read(&strings(&["run"])), Asked::default());
}

#[test]
fn a_line_is_taken_apart_into_arguments() {
    let words = words(r#"a "b c" "" d\"e  C:\f"#);
    assert_eq!(words, strings(&["a", "b c", "", "d\"e", r"C:\f"]));
}

#[test]
fn the_first_profile_that_runs_the_project_is_used() {
    let dir = tempfile::tempdir().expect("dir");
    let properties = dir.path().join("Properties");
    std::fs::create_dir(&properties).expect("folder");
    let text = r#"{ "profiles": {
        "IIS": { "commandName": "IISExpress" },
        "web": { "commandName": "Project", "commandLineArgs": "one \"two three\"",
            "applicationUrl": "http://localhost:5001", "environmentVariables": { "A": "1" } },
        "also": { "commandName": "Project", "environmentVariables": { "A": "2" } } } }"#;
    std::fs::write(properties.join("launchSettings.json"), text).expect("file");
    let (args, env) = profile(&dir.path().join("a.csproj"));
    assert_eq!(args, strings(&["one", "two three"]));
    let expected = json!({ "A": "1", "ASPNETCORE_URLS": "http://localhost:5001" });
    assert_eq!(Value::Object(env), expected);
}

#[test]
fn several_test_projects_are_noticed() {
    let dir = tempfile::tempdir().expect("dir");
    let text = r#"<PackageReference Include="Microsoft.NET.Test.Sdk" />"#;
    for name in ["a", "b"] {
        assert!(!several(dir.path()));
        std::fs::create_dir(dir.path().join(name)).expect("folder");
        std::fs::write(dir.path().join(name).join("t.csproj"), text).expect("file");
    }
    assert!(several(dir.path()));
    assert!(!several(&dir.path().join("a")));
    assert!(!several(&dir.path().join("a/t.csproj")));
}

#[test]
fn the_request_to_launch_begins_what_is_known_now() {
    let arguments = json!({ "processId": 7 });
    let launch = json!({ "type": "request", "seq": 2, "command": "launch", "arguments": {} });
    let begun_now = begun(launch, "attach", &arguments);
    assert_eq!(begun_now["command"], "attach");
    assert_eq!(begun_now["arguments"]["processId"], 7);
    let other = json!({ "type": "request", "seq": 3, "command": "threads" });
    assert_eq!(begun(other.clone(), "attach", &arguments), other);
}
