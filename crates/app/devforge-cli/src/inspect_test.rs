use std::path::Path;

use serde_json::{Value, json};

use super::{FailOn, Options, inspect};

const MANIFEST: &str = r#"schema = 1

[plugin]
id = "org.example.lang"
name = "Lang"
version = "0.1.0"
runtime = "process"
entry = "bin/lang"

[compatibility]
platform = ">=0.1.0"

[[extensions."org.devlive.devforge.platform.inspector"]]
id = "lang"
extensions = [".lang"]
impl = "inspector"
"#;

fn install(root: &Path) {
    let dir = root.join("org.example.lang");
    std::fs::create_dir_all(dir.join("locales")).expect("dir");
    std::fs::write(dir.join("plugin.toml"), MANIFEST).expect("manifest");
    std::fs::write(
        dir.join("locales/en.json"),
        r#"{ "lang.unused": "{name} is never used", "lang.broken": "Broken" }"#,
    )
    .expect("locales");
}

#[test]
fn problems_are_located_written_out_and_counted() {
    let plugins = tempfile::tempdir().expect("plugins");
    install(plugins.path());
    let project = tempfile::tempdir().expect("project");
    let file = project.path().join("src/a.lang");
    std::fs::create_dir_all(file.parent().expect("parent")).expect("dir");
    std::fs::write(&file, "one\ntwö three\n").expect("write");
    let seen = std::cell::RefCell::new(Value::Null);
    let call = |inspector: &super::Inspector<'_>, args: &Value| {
        assert_eq!(inspector.implementation, "inspector");
        *seen.borrow_mut() = args.clone();
        Ok(json!({ "problems": [
            { "path": file, "start": 9, "end": 14, "severity": "warning", "key": "lang.unused", "params": { "name": "three" } },
            { "path": file, "start": 0, "end": 3, "severity": "error", "key": "lang.broken" },
            { "path": file, "start": 4, "end": 4, "severity": "info", "key": "lang.other" },
        ] }))
    };
    let options = Options {
        project: project.path().to_path_buf(),
        classpath: vec![project.path().join("lib").join("a.jar")],
        ..Options::default()
    };
    let report = inspect(&[plugins.path().to_path_buf()], &options, &call).expect("inspect");
    assert_eq!(
        seen.borrow()["classpath"][0],
        json!(project.path().join("lib").join("a.jar"))
    );
    assert_eq!((report.errors, report.warnings), (1, 1));
    let unused = &report.problems[2];
    assert_eq!(unused.path, "src/a.lang");
    // `ö` is two bytes and one column.
    assert_eq!((unused.line, unused.column, unused.end_column), (2, 5, 10));
    assert_eq!(unused.message, "three is never used");
    assert_eq!(report.problems[1].message, "lang.other");
    assert_eq!(
        report.render_text().lines().next(),
        Some("src/a.lang:1:1: error: Broken [lang.broken]")
    );
    assert!(report.render_text().ends_with("1 error, 1 warning"));
    assert!(report.fails(FailOn::Error));
    assert!(report.fails(FailOn::Warning));
    assert!(!report.fails(FailOn::Never));

    let sarif = report.to_sarif();
    assert_eq!(sarif["version"], "2.1.0");
    let results = sarif["runs"][0]["results"].as_array().expect("results");
    assert_eq!(results[1]["level"], "note");
    assert_eq!(
        results[2]["locations"][0]["physicalLocation"]["region"]["startLine"],
        2
    );
    assert_eq!(
        sarif["runs"][0]["tool"]["driver"]["rules"]
            .as_array()
            .expect("rules")
            .len(),
        3
    );
}

#[test]
fn nothing_to_inspect_with_is_an_error() {
    let plugins = tempfile::tempdir().expect("plugins");
    let project = tempfile::tempdir().expect("project");
    let options = Options {
        project: project.path().to_path_buf(),
        ..Options::default()
    };
    let call = |_: &super::Inspector<'_>, _: &Value| Ok(Value::Null);
    let error = inspect(&[plugins.path().to_path_buf()], &options, &call).expect_err("none");
    assert_eq!(error.code(), "cli.inspect.no-inspector");
    let missing = Options {
        project: project.path().join("missing"),
        ..Options::default()
    };
    let error = inspect(&[plugins.path().to_path_buf()], &missing, &call).expect_err("missing");
    assert_eq!(error.code(), "cli.inspect.not-a-folder");
}
