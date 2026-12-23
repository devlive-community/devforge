use std::path::Path;

use serde_json::json;

use super::{Bundle, Prepared, check_runtime, config_name, launch, launcher};

fn server(dir: &Path) {
    std::fs::create_dir_all(dir.join("plugins")).expect("plugins");
    for name in [
        "org.eclipse.equinox.launcher_1.7.0.v1.jar",
        "org.eclipse.equinox.launcher_1.8.0.v2.jar",
        "org.eclipse.equinox.launcher.cocoa.macosx.aarch64_1.2.jar",
        "org.eclipse.jdt.ls.core_1.64.0.jar",
    ] {
        std::fs::write(dir.join("plugins").join(name), "").expect("jar");
    }
}

#[test]
fn the_newest_plain_launcher_starts_the_server() {
    let temp = tempfile::tempdir().expect("temp");
    assert_eq!(
        launcher(temp.path()).expect_err("empty").code(),
        "jdt.server-broken"
    );
    server(temp.path());
    let found = launcher(temp.path()).expect("launcher");
    assert!(found.ends_with("org.eclipse.equinox.launcher_1.8.0.v2.jar"));
}

#[test]
fn each_project_gets_a_workspace_of_its_own_in_the_data_folder() {
    if config_name().is_none() {
        return;
    }
    let temp = tempfile::tempdir().expect("temp");
    let dir = temp.path().join("server");
    server(&dir);
    let prepared = Prepared {
        server: dir.clone(),
        version: "1.64.0".into(),
        java: temp.path().join("java"),
        bundles: vec![Bundle {
            plugin: "com.example.sample".into(),
            resource: "extension".into(),
            path: temp.path().join("extension.jar"),
        }],
    };
    let data = temp.path().join("data");
    let settings = json!({ "java": {} });
    let cache = temp.path().join("cache");
    // Workspaces kept in the data folder before they moved go.
    let moved = data.join("workspaces").join("MyApp-0");
    std::fs::create_dir_all(&moved).expect("dir");
    let one = launch(
        &prepared,
        &data,
        Some(&cache),
        Path::new("/work/My App"),
        &settings,
    )
    .expect("launch");
    let other = launch(
        &prepared,
        &data,
        Some(&cache),
        Path::new("/other/My App"),
        &settings,
    )
    .expect("launch");
    assert!(
        !data.join("workspaces").exists(),
        "the old workspaces are gone"
    );
    assert_eq!(one["command"], json!(temp.path().join("java")));
    assert_eq!(one["cwd"], json!("/work/My App"));
    assert_eq!(one["settings"], settings);
    assert_eq!(one["initializationOptions"]["settings"], settings);
    assert_eq!(
        one["initializationOptions"]["bundles"],
        json!([temp.path().join("extension.jar")])
    );
    let args: Vec<String> = serde_json::from_value(one["args"].clone()).expect("args");
    let after = |flag: &str| {
        let at = args.iter().position(|a| a == flag).expect(flag);
        args[at + 1].clone()
    };
    assert!(after("-jar").ends_with("org.eclipse.equinox.launcher_1.8.0.v2.jar"));
    assert_eq!(
        Path::new(&after("-configuration")),
        data.join("config").join("1.64.0").as_path()
    );
    let workspace = after("-data");
    assert!(workspace.starts_with(&cache.join("workspaces").display().to_string()));
    assert!(workspace.contains("MyApp-"), "{workspace}");
    assert_ne!(
        workspace,
        other["args"][args.len() - 1].as_str().expect("data")
    );
    assert!(
        args.iter()
            .any(|a| a.starts_with("-Dosgi.sharedConfiguration.area=")
                && a.ends_with(config_name().expect("config")))
    );
    // The project's folder stays the user's own.
    assert!(
        args.iter()
            .any(|a| a == "-Djava.import.generatesMetadataFilesAtProjectRoot=false")
    );
}

#[test]
fn the_server_needs_java_25() {
    check_runtime("25.0.5.1+2").expect("25");
    check_runtime("26").expect("26");
    for old in ["21.0.13.1+2", "", "x"] {
        let error = check_runtime(old).expect_err(old);
        assert_eq!(error.code(), "jdt.runtime-too-old");
    }
}
