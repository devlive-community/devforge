use super::{
    Crate, Edge, INDEPENDENCE_RULE, ISOLATION_RULE, LAYER_RULE, check_edges, layer_of, plugin_of,
};

fn krate(name: &str, dir: &str) -> Crate {
    Crate {
        name: name.into(),
        dir: dir.into(),
    }
}

fn edge(from: Crate, to: Crate) -> Edge {
    Edge { from, to }
}

#[test]
fn maps_directories_to_layers() {
    assert_eq!(layer_of("crates/base/devforge-base/"), Some((0, "base")));
    assert_eq!(layer_of("plugins/java/java-parser/"), Some((4, "plugins")));
    assert_eq!(layer_of("crates/app/devforge-cli/"), Some((5, "app")));
    assert_eq!(layer_of("xtask/"), None);
    assert_eq!(plugin_of("plugins/maven/maven-core/"), Some("maven"));
    assert_eq!(plugin_of("crates/base/devforge-base/"), None);
}

#[test]
fn allows_downward_and_same_layer_dependencies() {
    let base = krate("devforge-base", "crates/base/devforge-base/");
    let text = krate("devforge-text", "crates/base/devforge-text/");
    let vfs = krate("devforge-vfs", "crates/platform/devforge-vfs/");
    let edges = [edge(vfs, base.clone()), edge(text, base)];
    assert!(check_edges(&edges).is_empty());
}

#[test]
fn rejects_upward_dependencies() {
    let base = krate("devforge-base", "crates/base/devforge-base/");
    let vfs = krate("devforge-vfs", "crates/platform/devforge-vfs/");
    let violations = check_edges(&[edge(base, vfs)]);
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].rule, LAYER_RULE);
}

#[test]
fn plugins_reach_other_plugins_only_through_api_crates() {
    let maven = krate("maven-import", "plugins/maven/maven-import/");
    let jvm_api = krate("jvm-api", "plugins/jvm/jvm-api/");
    let jvm_internal = krate("jvm-classfile", "plugins/jvm/jvm-classfile/");
    let same_plugin = krate("maven-model", "plugins/maven/maven-model/");

    assert!(check_edges(&[edge(maven.clone(), jvm_api)]).is_empty());
    assert!(check_edges(&[edge(maven.clone(), same_plugin)]).is_empty());
    let violations = check_edges(&[edge(maven, jvm_internal)]);
    assert_eq!(violations.len(), 1);
    assert_eq!(violations[0].rule, ISOLATION_RULE);
}

#[test]
fn nothing_outside_plugins_depends_on_a_plugin() {
    let backend = krate("terminal-backend", "plugins/terminal/backend/");
    let sdk = krate(
        "devforge-process-sdk",
        "crates/plugin-host/devforge-process-sdk/",
    );
    let desktop = krate("devforge-desktop", "crates/app/devforge-desktop/");
    let xtask = krate("xtask", "xtask/");
    // A plugin uses the platform's crates.
    assert!(check_edges(&[edge(backend.clone(), sdk)]).is_empty());
    // Even the application, a higher layer, may not take a plugin's code in.
    let violations = check_edges(&[edge(desktop, backend.clone()), edge(xtask, backend)]);
    assert_eq!(violations.len(), 2);
    assert!(violations.iter().all(|v| v.rule == INDEPENDENCE_RULE));
}
