use devforge_plugin_manifest::Manifest;
use serde_json::json;

use super::{AUTO, OFF, Routes, choice, order, route_def};

fn manifest() -> Manifest {
    Manifest::parse(
        r#"schema = 1
[plugin]
id = "com.example.sample"
name = "plugin.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1.0"
"#,
    )
    .expect("manifest")
}

fn names(list: &[(String, u8)]) -> Vec<&str> {
    list.iter().map(|(p, _)| p.as_str()).collect()
}

#[test]
fn the_users_choice_comes_first_then_the_declared_order_then_the_rest() {
    let candidates = || {
        vec![
            ("x/late".to_string(), 0u8),
            ("x/server".to_string(), 1),
            ("x/native".to_string(), 2),
            ("x/other".to_string(), 3),
        ]
    };
    let defaults = vec!["x/native".to_string(), "x/server".to_string()];
    assert_eq!(
        names(&order(candidates(), &defaults, None)),
        ["x/native", "x/server", "x/late", "x/other"]
    );
    assert_eq!(
        names(&order(candidates(), &defaults, Some("x/other"))),
        ["x/other", "x/native", "x/server", "x/late"]
    );
    assert!(order(candidates(), &defaults, Some(OFF)).is_empty());
    assert_eq!(
        names(&order(candidates(), &[], None)),
        ["x/late", "x/server", "x/native", "x/other"]
    );
}

#[test]
fn choices_are_read_per_language_and_capability() {
    let routes = json!({ "java": { "completion": "x/server", "hover": AUTO, "definition": "" } });
    assert_eq!(
        choice(Some(&routes), "java", "completion").as_deref(),
        Some("x/server")
    );
    assert_eq!(choice(Some(&routes), "java", "hover"), None);
    assert_eq!(choice(Some(&routes), "java", "definition"), None);
    assert_eq!(choice(Some(&routes), "xml", "completion"), None);
    assert_eq!(choice(None, "java", "completion"), None);
}

#[test]
fn declarations_are_checked_and_merged() {
    let manifest = manifest();
    let def = route_def(
        &manifest,
        &json!({ "language": "java", "capability": "completion", "providers": ["a/n", "b/s"] }),
    )
    .expect("route");
    let routes = Routes::default();
    routes.add(def);
    routes.add(
        route_def(
            &manifest,
            &json!({ "language": "java", "capability": "completion", "providers": ["b/s", "c/t"] }),
        )
        .expect("route"),
    );
    assert_eq!(routes.defaults("java", "completion"), ["a/n", "b/s", "c/t"]);
    assert!(routes.defaults("java", "hover").is_empty());
    routes.remove_plugin(manifest.id());
    assert!(routes.defaults("java", "completion").is_empty());

    for payload in [
        json!({ "language": "", "capability": "completion", "providers": ["a/n"] }),
        json!({ "language": "java", "capability": "codeLens", "providers": ["a/n"] }),
        json!({ "language": "java", "capability": "hover", "providers": [] }),
        json!({ "language": "java", "capability": "hover", "providers": ["plain"] }),
        json!({ "language": "java", "capability": "hover", "providers": ["a/n"], "x": 1 }),
    ] {
        let error = route_def(&manifest, &payload).expect_err("refused");
        assert_eq!(error.code(), "plugin.contribution.invalid", "{payload}");
    }
}
