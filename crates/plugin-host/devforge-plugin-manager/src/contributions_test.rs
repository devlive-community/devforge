use devforge_base::PluginId;
use devforge_ext::{ExtensionPointDescriptor, ExtensionRegistry};
use devforge_plugin_manifest::Manifest;

use super::{ACTIONS_POINT, PluginExtension, SETTINGS_POINT, load_contributions};

const IMPORTERS: &str = "org.devlive.devforge.platform.projectImporter";

fn platform_registry() -> ExtensionRegistry {
    let registry = ExtensionRegistry::new();
    for (id, declarative) in [
        (IMPORTERS, false),
        (ACTIONS_POINT, true),
        (SETTINGS_POINT, true),
    ] {
        registry
            .declare(ExtensionPointDescriptor {
                id: id.to_string(),
                owner: PluginId::platform(),
                dynamic: true,
                declarative,
            })
            .expect("declare");
    }
    registry
}

fn maven() -> Manifest {
    Manifest::parse(
        r#"
schema = 1
[plugin]
id = "org.devlive.devforge.maven"
name = "plugin.maven.name"
version = "1.0.0"
runtime = "wasm"
entry = "plugin.wasm"
[optional-dependencies]
"org.devlive.devforge.spring-boot" = "*"
[[extension-points]]
name = "importContributor"
dynamic = true
declarative = true
[[extensions."org.devlive.devforge.platform.projectImporter"]]
id = "maven"
impl = "maven-importer"
order = "before:gradle"
[[extensions."org.devlive.devforge.platform.projectImporter"]]
id = "maven-boot"
impl = "boot-importer"
requires = ["org.devlive.devforge.spring-boot"]
[[extensions."org.devlive.devforge.maven.importContributor"]]
id = "own"
[[actions]]
id = "maven.reload"
command = "maven.reload"
text = "action.maven.reload"
[settings]
schema = "schemas/maven.json"
"#,
    )
    .expect("manifest")
}

#[test]
fn registers_contributions_without_running_code() {
    let registry = platform_registry();
    let manifest = maven();
    let loaded = load_contributions(&registry, &manifest, &|_| false).expect("load");

    assert_eq!(
        loaded.declared_points,
        ["org.devlive.devforge.maven.importContributor"]
    );
    assert_eq!(loaded.skipped.len(), 1, "spring-boot is not available");
    let importers = registry.instances::<PluginExtension>(IMPORTERS);
    assert_eq!(importers.len(), 1);
    assert_eq!(importers[0].implementation, "maven-importer");
    assert_eq!(
        registry
            .extensions("org.devlive.devforge.maven.importContributor")
            .len(),
        1
    );
    let actions = registry.extensions(ACTIONS_POINT);
    assert_eq!(
        actions[0].declared_value().expect("data")["command"],
        "maven.reload"
    );
    assert_eq!(registry.extensions(SETTINGS_POINT).len(), 1);

    super::unload_contributions(&registry, manifest.id());
    assert!(registry.extensions(IMPORTERS).is_empty());
    assert!(registry.extensions(ACTIONS_POINT).is_empty());
    assert!(
        registry
            .descriptor("org.devlive.devforge.maven.importContributor")
            .is_none()
    );

    let with_boot = load_contributions(&registry, &manifest, &|_| true).expect("reload");
    assert!(with_boot.skipped.is_empty());
    assert_eq!(registry.instances::<PluginExtension>(IMPORTERS).len(), 2);
}

#[test]
fn rolls_back_everything_on_error() {
    let registry = platform_registry();
    let mut manifest = maven();
    // Data without an implementation on a code-only point is rejected.
    manifest
        .extensions
        .get_mut(IMPORTERS)
        .expect("importers")
        .push(serde_json::json!({ "id": "plain" }));
    let error = load_contributions(&registry, &manifest, &|_| true).expect_err("rejected");
    assert_eq!(error.code(), "plugin.contribution.rejected");
    assert!(registry.extensions(IMPORTERS).is_empty());
    assert!(
        registry
            .descriptor("org.devlive.devforge.maven.importContributor")
            .is_none()
    );

    let mut bad_order = maven();
    bad_order.extensions.get_mut(IMPORTERS).expect("importers")[0]["order"] = "sideways".into();
    assert_eq!(
        load_contributions(&registry, &bad_order, &|_| true)
            .expect_err("order")
            .code(),
        "plugin.contribution.invalid-order"
    );
}
