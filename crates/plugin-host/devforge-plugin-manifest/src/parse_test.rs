use devforge_base::PluginId;
use semver::Version;

use crate::{DynamicMode, Edition, Level, Manifest, PluginKind, Runtime};

const MAVEN: &str = r#"
schema = 1

[plugin]
id          = "org.devlive.devforge.maven"
name        = "plugin.maven.name"
version     = "1.4.2"
vendor      = { name = "DevLive", url = "https://devlive.org" }
license     = "Apache-2.0"
category    = "build-tools"
edition     = "community"
runtime     = "wasm"
entry       = "plugin.wasm"
dynamic     = "auto"

[compatibility]
platform    = ">=1.0.0, <2.0.0"
api         = { "devforge:platform" = "^1.2", "devforge:lang" = "^1.0" }
os          = ["macos", "windows", "linux"]

[dependencies]
"org.devlive.devforge.jvm"        = "^1.0"
"org.devlive.devforge.jvm-bridge" = "^1.2"

[optional-dependencies]
"org.devlive.devforge.spring-boot" = ">=2.0"

[incompatible]
"com.example.old-maven-helper" = "*"

[permissions]
fs       = ["project:rw", "user:~/.m2:rw"]
process  = ["@toolchain:maven"]
network  = ["repo.maven.apache.org", "*.aliyun.com"]

[activation]
on = ["workspaceContains:**/pom.xml", "command:maven.*"]

[[extension-points]]
name      = "maven.importContributor"
interface = "devforge:maven/import-contributor@1.0.0"
area      = "project"
dynamic   = true

[[extensions."org.devlive.devforge.platform.projectImporter"]]
id       = "maven"
impl     = "maven-importer"
patterns = ["pom.xml"]
order    = "before:gradle"

[[services]]
interface = "devforge:maven/projects-manager@1.0.0"
impl      = "projects-manager"
level     = "project"

[[actions]]
id = "maven.reload"
command = "maven.reload"
text = "action.maven.reload"
when = "maven.projectOpen"
groups = ["ToolWindow.Maven.Toolbar"]

[settings]
schema = "schemas/maven-settings.json"
page   = { parent = "build-tools", title = "settings.maven.title" }
"#;

#[test]
fn parses_a_complete_plugin_manifest() {
    let manifest = Manifest::parse(MAVEN).expect("parse");
    assert_eq!(manifest.id().as_str(), "org.devlive.devforge.maven");
    assert_eq!(manifest.plugin.version, Version::new(1, 4, 2));
    assert_eq!(manifest.plugin.runtime, Some(Runtime::Wasm));
    assert_eq!(manifest.plugin.dynamic, DynamicMode::Auto);
    assert_eq!(manifest.settings_version(), Some(1));
    assert_eq!(manifest.plugin.edition, Edition::Community);
    assert_eq!(manifest.plugin.kind, PluginKind::Plugin);
    assert!(
        manifest
            .compatibility
            .platform
            .as_ref()
            .expect("platform")
            .matches(&Version::new(1, 9, 0))
    );
    let jvm = PluginId::parse("org.devlive.devforge.jvm").expect("id");
    assert!(manifest.dependencies[&jvm].matches(&Version::new(1, 3, 0)));
    assert_eq!(manifest.extension_points[0].area, Level::Project);
    assert_eq!(
        manifest.extension_point_id(&manifest.extension_points[0]),
        "org.devlive.devforge.maven.maven.importContributor"
    );
    let importers = &manifest.extensions["org.devlive.devforge.platform.projectImporter"];
    assert_eq!(importers[0]["order"], "before:gradle");
    assert_eq!(manifest.services[0].implementation, "projects-manager");
    assert_eq!(manifest.permissions.fs.len(), 2);
    assert_eq!(manifest.activation.on.len(), 2);

    let round_trip = Manifest::parse(&manifest.to_toml().expect("encode")).expect("reparse");
    assert_eq!(round_trip, manifest);
}

#[test]
fn parses_packs_and_restart_only_plugins() {
    let pack = Manifest::parse(
        r#"
schema = 1
[plugin]
id = "org.devlive.devforge.pack.java"
kind = "pack"
name = "pack.java.name"
version = "1.2.0"
[pack]
members = [
  { id = "org.devlive.devforge.java", version = "^1.4" },
  { id = "org.devlive.devforge.java-jdt", version = "^1.0", optional = true, transitional = true },
]
"#,
    )
    .expect("pack");
    assert!(pack.is_pack());
    let members = &pack.pack.as_ref().expect("members").members;
    assert!(members[1].optional && members[1].transitional);

    let native = Manifest::parse(
        r#"
schema = 1
[plugin]
id = "org.devlive.devforge.java"
name = "plugin.java.name"
version = "2.0.0"
runtime = "native"
dynamic = false
"#,
    )
    .expect("native");
    assert_eq!(native.plugin.dynamic, DynamicMode::RestartRequired);
}

#[test]
fn reports_errors_with_positions() {
    let typo = "schema = 1\n[plugin]\nid = \"org.devlive.devforge.x\"\nname = \"n\"\nversion = \"1.0.0\"\nruntme = \"wasm\"\n";
    let error = Manifest::parse(typo).expect_err("unknown field");
    assert_eq!(error.code(), "manifest.invalid");
    let json = serde_json::to_value(&error).expect("json");
    assert_eq!(json["params"]["line"], 6);

    let bad_version = typo.replace("runtme", "runtime").replace("1.0.0", "one");
    assert_eq!(
        Manifest::parse(&bad_version).expect_err("version").code(),
        "manifest.invalid"
    );

    let bad_id = "schema = 1\n[plugin]\nid = \"Not An Id\"\nname = \"n\"\nversion = \"1.0.0\"\n";
    assert_eq!(
        Manifest::parse(bad_id).expect_err("id").code(),
        "manifest.invalid"
    );

    let future = "schema = 2\n[plugin]\nfancy = true\n";
    assert_eq!(
        Manifest::parse(future).expect_err("schema").code(),
        "manifest.schema.unsupported"
    );
    let dynamic = "schema = 1\n[plugin]\nid = \"org.devlive.devforge.x\"\nname = \"n\"\nversion = \"1.0.0\"\ndynamic = \"sometimes\"\n";
    assert_eq!(
        Manifest::parse(dynamic).expect_err("dynamic").code(),
        "manifest.invalid"
    );
}
