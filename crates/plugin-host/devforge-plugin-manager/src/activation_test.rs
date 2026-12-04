use devforge_base::PluginId;
use devforge_plugin_manifest::Manifest;

use super::{ActivationIndex, Trigger, glob_matches};

fn manifest(name: &str, events: &[&str]) -> Manifest {
    let on = events
        .iter()
        .map(|e| format!("\"{e}\""))
        .collect::<Vec<_>>()
        .join(", ");
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.{name}\"\nname = \"plugin.{name}.name\"\nversion = \"1.0.0\"\n[activation]\non = [{on}]\n"
    ))
    .expect("manifest")
}

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

#[test]
fn matches_triggers_to_plugins() {
    let mut index = ActivationIndex::new();
    index.add(&manifest(
        "maven",
        &["workspaceContains:**/pom.xml", "command:maven.*"],
    ));
    index.add(&manifest(
        "lombok",
        &["onPlugin:org.devlive.devforge.java", "onLanguage:java"],
    ));
    index.add(&manifest("git", &["*"]));
    index.add(&manifest("lazy", &[]));

    assert_eq!(index.matching(&Trigger::Startup), [id("git")].into());
    assert_eq!(
        index.matching(&Trigger::Command("maven.reload".into())),
        [id("maven")].into()
    );
    assert!(
        index
            .matching(&Trigger::Command("gradle.reload".into()))
            .is_empty()
    );
    assert_eq!(
        index.matching(&Trigger::WorkspaceFile("services/api/pom.xml".into())),
        [id("maven")].into()
    );
    assert_eq!(
        index.matching(&Trigger::Language("java".into())),
        [id("lombok")].into()
    );
    assert_eq!(
        index.matching(&Trigger::PluginActivated(id("java"))),
        [id("lombok")].into()
    );
    assert!(index.is_lazy(&id("lazy")) && !index.is_lazy(&id("maven")));
    assert_eq!(index.workspace_patterns()[&id("maven")], ["**/pom.xml"]);

    index.remove(&id("maven"));
    assert!(
        index
            .matching(&Trigger::Command("maven.reload".into()))
            .is_empty()
    );
}

#[test]
fn matches_globs() {
    assert!(glob_matches("**/pom.xml", "pom.xml"));
    assert!(glob_matches("**/pom.xml", "a/b/pom.xml"));
    assert!(glob_matches("*.gradle*", "build.gradle.kts"));
    assert!(!glob_matches("*.gradle", "sub/build.gradle"));
    assert!(glob_matches("src/**/*.java", "src/main/java/A.java"));
    assert!(glob_matches("src/?.txt", "src/a.txt"));
    assert!(!glob_matches("src/?.txt", "src/ab.txt"));
    assert!(glob_matches("**", "anything/at/all"));
}
