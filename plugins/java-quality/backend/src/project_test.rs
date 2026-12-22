use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Choices, checks_open_files, code, job, rules};

fn choices(values: serde_json::Value) -> Choices {
    Choices::of(&values.as_object().cloned().unwrap_or_default())
}

#[test]
fn a_tool_checks_by_the_projects_rules_or_the_chosen_ones() {
    let dir = tempfile::tempdir().expect("temp");
    let project = dir.path();
    let default = choices(json!({}));
    assert_eq!(rules("checkstyle", project, &default), None);
    assert_eq!(rules("pmd", project, &default).as_deref(), Some(""));
    assert_eq!(rules("spotbugs", project, &default).as_deref(), Some(""));

    let chosen = choices(json!({
        "java-quality.checkstyle": "google",
        "java-quality.pmd": "project",
        "java-quality.spotbugs": false,
    }));
    assert_eq!(
        rules("checkstyle", project, &chosen).as_deref(),
        Some("/google_checks.xml")
    );
    assert_eq!(rules("pmd", project, &chosen), None);
    assert_eq!(rules("spotbugs", project, &chosen), None);

    for name in ["checkstyle.xml", "pmd.xml", "spotbugs-exclude.xml"] {
        std::fs::write(project.join(name), "").expect("write");
    }
    for (tool, name) in [
        ("checkstyle", "checkstyle.xml"),
        ("pmd", "pmd.xml"),
        ("spotbugs", "spotbugs-exclude.xml"),
    ] {
        let file = project.join(name).display().to_string();
        assert_eq!(rules(tool, project, &default), Some(file));
    }
}

#[test]
fn open_files_are_checked_only_by_rules_chosen_for_them() {
    assert!(checks_open_files("checkstyle", "/google_checks.xml"));
    assert!(checks_open_files("pmd", "/p/pmd.xml"));
    assert!(!checks_open_files("pmd", ""));
    assert!(!checks_open_files("spotbugs", "/p/spotbugs-exclude.xml"));
}

#[test]
fn the_model_names_sources_classes_and_libraries() {
    let java = |name: &str| {
        json!({
            "kind": "java",
            "contentRoots": [{ "sourceRoots": [
                { "kind": "main", "path": format!("file:///p/{name}/src/main/java") },
                { "kind": "test", "path": format!("file:///p/{name}/src/test/java") },
                { "kind": "resources", "path": format!("file:///p/{name}/src/main/resources") },
            ] }],
            "properties": { "java": { "output": format!("file:///p/{name}/target/classes") } },
        })
    };
    let model = json!({
        "modules": { "a": java("a"), "p": { "kind": "maven-aggregator" } },
        "libraries": {
            "x": { "classes": ["file:///m/x.jar"] },
            "y": { "classes": ["file:///m/x.jar", "jrt:/java.base"] },
        },
    });
    let found = code(&model);
    assert_eq!(
        found.sources,
        [
            PathBuf::from("/p/a/src/main/java"),
            PathBuf::from("/p/a/src/test/java")
        ]
    );
    assert_eq!(found.classes, [PathBuf::from("/p/a/target/classes")]);
    assert_eq!(found.libraries, [PathBuf::from("/m/x.jar")]);
    assert_eq!(
        job(Path::new("/p"), "/p/pmd.xml", &found),
        "project=/p\nrules=/p/pmd.xml\nsource=/p/a/src/main/java\nsource=/p/a/src/test/java\n\
         classes=/p/a/target/classes\nlibrary=/m/x.jar\n"
    );
}
