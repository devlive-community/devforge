use std::fs;

use super::*;

const PACKAGE: &str = r#"{
  "name": "shop",
  "config": { "scripts": { "not": "one" } },
  "scripts": {
    "dev": "vite",
    "say \"hi\"": "echo {\"a\": 1}",
    "build": "tsc && vite build"
  },
  "devDependencies": { "vite": "^7.0.0" }
}
"#;

fn anywhere(name: &str) -> Option<PathBuf> {
    Some(Path::new("/bin").join(name))
}

#[test]
fn scripts_are_found_with_their_lines() {
    let found: Vec<(String, usize)> = scripts(PACKAGE)
        .into_iter()
        .map(|s| (s.name, s.line))
        .collect();
    assert_eq!(
        found,
        [
            ("dev".to_string(), 4),
            ("say \"hi\"".to_string(), 5),
            ("build".to_string(), 6)
        ]
    );
    // While one is being written the others stay.
    let half = "{\n \"scripts\": {\n  \"dev\": \"vi\n  ,\"test\": \"vitest\"\n";
    let names: Vec<String> = scripts(half).into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["dev", "test"]);
    assert_eq!(scripts(half)[1].line, 3);
}

#[test]
fn a_script_is_run_where_its_package_is() {
    let project = Path::new("/work");
    let root = project.join("package.json");
    let inner = project.join("web/shop/package.json");
    let place = &places(project, &root, PACKAGE)[0];
    assert_eq!(*place, json!({ "line": 4, "name": "dev" }));
    assert_eq!(
        produce_script(project, &root, PACKAGE, 4),
        Some(json!({ "name": "dev", "options": { "script": "dev" } }))
    );
    assert_eq!(
        places(project, &inner, PACKAGE)[2],
        json!({ "line": 6, "name": "build (shop)" })
    );
    assert_eq!(
        produce_script(project, &inner, PACKAGE, 6),
        Some(
            json!({ "name": "build (shop)", "options": { "script": "build", "folder": "web/shop" } })
        )
    );
    assert_eq!(produce_script(project, &root, PACKAGE, 0), None);
    assert!(places(project, &project.join("my-package.json"), PACKAGE).is_empty());
}

#[test]
fn files_are_run_by_node() {
    let project = Path::new("/work");
    assert_eq!(
        produce_node(project, Path::new("/work/tools/a.mts")),
        Some(json!({ "name": "a.mts", "options": { "file": "tools/a.mts" } }))
    );
    for none in ["/work/a.d.ts", "/work/a.tsx", "/work/a.json", "/other/a.js"] {
        assert_eq!(produce_node(project, Path::new(none)), None, "{none}");
    }
    let options = NodeOptions {
        file: "a.js".into(),
        arguments: vec!["one".into()],
        node_options: vec!["--watch".into()],
        environment: vec!["PORT=1".into(), " ".into()],
        ..NodeOptions::default()
    };
    let answer = node(project, &options, &anywhere).expect("answer");
    let file = project.join("a.js").display().to_string();
    assert_eq!(answer["args"], json!(["--watch", file, "one"]));
    assert_eq!(answer["env"], json!({ "PORT": "1" }));
    let error = node(project, &options, &|_| None).expect_err("no node");
    assert_eq!(error.code(), "javascript.program-missing");
}

#[test]
fn the_projects_package_manager_runs_its_scripts() {
    let temp = tempfile::tempdir().expect("temp");
    let project = temp.path();
    let web = project.join("web");
    fs::create_dir(&web).expect("folder");
    fs::write(web.join("package.json"), PACKAGE).expect("package");
    let options = |arguments: &[&str]| ScriptOptions {
        script: "dev".into(),
        folder: "web".into(),
        arguments: arguments.iter().map(ToString::to_string).collect(),
        ..ScriptOptions::default()
    };
    let run = |options: &ScriptOptions| script(project, options, &anywhere);

    let npm = run(&options(&["--port", "1"])).expect("npm");
    assert_eq!(npm["command"], json!(Path::new("/bin").join("npm")));
    assert_eq!(npm["args"], json!(["run", "dev", "--", "--port", "1"]));
    assert_eq!(npm["cwd"], json!(web));

    fs::write(project.join("pnpm-lock.yaml"), "").expect("lock");
    let pnpm = run(&options(&["--port", "1"])).expect("pnpm");
    assert_eq!(pnpm["command"], json!(Path::new("/bin").join("pnpm")));
    assert_eq!(pnpm["args"], json!(["run", "dev", "--port", "1"]));

    // What package.json names comes before a lock file beside it.
    let named = PACKAGE.replacen('{', r#"{ "packageManager": "yarn@4.1.0","#, 1);
    fs::write(web.join("package.json"), named).expect("package");
    assert_eq!(manager(project, &web), "yarn");

    let missing = ScriptOptions {
        script: "none".into(),
        ..options(&[])
    };
    let error = run(&missing).expect_err("no script");
    assert_eq!(error.code(), "javascript.script-missing");
    let nowhere = ScriptOptions {
        folder: "api".into(),
        ..options(&[])
    };
    let error = run(&nowhere).expect_err("no package");
    assert_eq!(error.code(), "javascript.package-missing");
    let odd = ScriptOptions {
        environment: vec!["PORT".into()],
        ..options(&[])
    };
    let error = run(&odd).expect_err("no value");
    assert_eq!(error.code(), "javascript.environment-invalid");
}
