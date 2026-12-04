use crate::{ActivationEvent, Manifest, Severity, validate, validate_files};

fn manifest(body: &str) -> Manifest {
    Manifest::parse(&format!(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.maven\"\nname = \"plugin.maven.name\"\nversion = \"1.0.0\"\n{body}"
    ))
    .expect("parse")
}

fn codes(manifest: &Manifest) -> Vec<String> {
    validate(manifest)
        .into_iter()
        .filter(|d| d.severity == Severity::Error)
        .map(|d| d.problem.code().to_string())
        .collect()
}

#[test]
fn a_well_formed_plugin_has_no_errors() {
    let m = manifest(
        r#"
runtime = "wasm"
entry = "plugin.wasm"
[compatibility]
platform = "^1.0"
os = ["linux"]
[dependencies]
"org.devlive.devforge.jvm" = "^1.0"
[permissions]
fs = ["project:rw", "user:~/.m2:rw"]
process = ["@toolchain:maven"]
network = ["repo.maven.apache.org", "*.aliyun.com", "@settings:maven.mirrors"]
workspace = ["model:write"]
ui = ["toolwindow"]
[activation]
on = ["workspaceContains:**/pom.xml", "command:maven.*"]
[[extensions."org.devlive.devforge.platform.projectImporter"]]
id = "maven"
[[extensions."org.devlive.devforge.jvm.repositoryProvider"]]
id = "central"
[[actions]]
id = "maven.reload"
command = "maven.reload"
text = "action.maven.reload"
when = "maven.projectOpen && !maven.busy"
"#,
    );
    assert_eq!(codes(&m), Vec::<String>::new());
    assert!(validate(&m).is_empty(), "{:?}", validate(&m));
}

#[test]
fn reports_structural_problems() {
    let m = manifest(
        r#"
runtime = "wasm"
[dependencies]
"org.devlive.devforge.maven" = "^1.0"
"org.devlive.devforge.jvm" = "^1.0"
[incompatible]
"org.devlive.devforge.jvm" = "*"
[permissions]
fs = ["/etc:rw"]
network = ["localhost"]
ui = ["everything"]
[activation]
on = ["whenever"]
[[extension-points]]
name = "importer"
[[extension-points]]
name = "importer"
[[extensions."org.devlive.devforge.platform.projectImporter"]]
id = "maven"
requires = ["org.devlive.devforge.spring-boot"]
[[extensions."org.devlive.devforge.platform.projectImporter"]]
id = "maven"
[[actions]]
id = "a"
command = "a"
text = "action.a"
when = "x &&"
"#,
    );
    let mut found = codes(&m);
    found.sort();
    found.dedup();
    assert_eq!(
        found,
        [
            "manifest.action.invalid-when",
            "manifest.activation.invalid",
            "manifest.dependency.required-and-incompatible",
            "manifest.dependency.self",
            "manifest.entry.missing",
            "manifest.extension-point.duplicate",
            "manifest.extension.duplicate-id",
            "manifest.extension.requires-undeclared",
            "manifest.permission.invalid",
        ]
    );
}

#[test]
fn enforces_pack_and_runtime_rules() {
    let pack = Manifest::parse(
        "schema = 1\n[plugin]\nid = \"org.devlive.devforge.pack.java\"\nkind = \"pack\"\nname = \"pack.java.name\"\nversion = \"1.0.0\"\nruntime = \"wasm\"\nentry = \"x.wasm\"\n[compatibility]\nplatform = \"^1\"\n[pack]\nmembers = [{ id = \"org.devlive.devforge.java\", version = \"^1\" }, { id = \"org.devlive.devforge.java\", version = \"^1\" }]\n",
    )
    .expect("parse");
    let mut found = codes(&pack);
    found.sort();
    assert_eq!(
        found,
        [
            "manifest.pack.duplicate-member",
            "manifest.pack.has-contributions"
        ]
    );

    let third_party_native = Manifest::parse(
        "schema = 1\n[plugin]\nid = \"com.example.fast\"\nname = \"plugin.fast.name\"\nversion = \"1.0.0\"\nruntime = \"native\"\n",
    )
    .expect("parse");
    assert!(codes(&third_party_native).contains(&"manifest.runtime.native-forbidden".to_string()));

    let warnings: Vec<_> = validate(&manifest("runtime = \"wasm\"\nentry = \"p.wasm\"\n"))
        .into_iter()
        .map(|d| (d.severity, d.problem.code().to_string()))
        .collect();
    assert!(warnings.contains(&(Severity::Warning, "manifest.activation.none".into())));
    assert!(warnings.contains(&(
        Severity::Warning,
        "manifest.compatibility.platform-missing".into()
    )));
}

#[test]
fn checks_referenced_files() {
    let m = manifest(
        r#"
runtime = "wasm"
entry = "plugin.wasm"
[settings]
schema = "../outside.json"
[[actions]]
id = "a"
command = "a"
text = "action.a"
icon = "icons/a.svg"
[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "maven"
view = "ui/views/maven.toml"
"#,
    );
    let present = ["plugin.wasm", "icons/a.svg"];
    let found: Vec<_> = validate_files(&m, &|path| present.contains(&path))
        .into_iter()
        .map(|d| d.problem.code().to_string())
        .collect();
    assert_eq!(
        found,
        ["manifest.file.outside-package", "manifest.file.missing"]
    );
}

#[test]
fn parses_activation_events() {
    assert_eq!(ActivationEvent::parse("*"), Some(ActivationEvent::Startup));
    assert_eq!(
        ActivationEvent::parse("onLanguage:java"),
        Some(ActivationEvent::Language("java".into()))
    );
    assert_eq!(ActivationEvent::parse("command:"), None);
    assert_eq!(ActivationEvent::parse("onMoonrise:full"), None);
}

const ZH_CN: &str = r#"
schema = 1
[plugin]
id = "org.devlive.devforge.lang-pack.zh-cn"
kind = "language-pack"
name = "lang-pack.zh-cn.name"
version = "1.0.0"
[compatibility]
platform = "^1.0"
[language-pack]
locale = "zh-CN"
native-name = "简体中文"
targets = [
  { plugin = "org.devlive.devforge.platform", version = "^1.0", file = "translations/platform.json" },
  { plugin = "org.devlive.devforge.maven", version = "^1.3", file = "translations/maven.json" },
]
"#;

#[test]
fn accepts_language_packs_and_checks_their_files() {
    let pack = Manifest::parse(ZH_CN).expect("parse");
    assert!(pack.is_language_pack());
    let decl = pack.language_pack.as_ref().expect("decl");
    assert_eq!(decl.native_name, "简体中文");
    assert!(validate(&pack).is_empty(), "{:?}", validate(&pack));

    let present = ["translations/platform.json"];
    let missing: Vec<_> = validate_files(&pack, &|path| present.contains(&path))
        .into_iter()
        .map(|d| d.problem.code().to_string())
        .collect();
    assert_eq!(missing, ["manifest.file.missing"]);
}

#[test]
fn rejects_malformed_language_packs() {
    let broken = ZH_CN
        .replace("locale = \"zh-CN\"", "locale = \"Chinese\"")
        .replace(
            "\"org.devlive.devforge.maven\"",
            "\"org.devlive.devforge.platform\"",
        )
        .replace("translations/maven.json", "translations/maven.yaml")
        .replace(
            "[compatibility]",
            "runtime = \"wasm\"\nentry = \"x.wasm\"\n[compatibility]",
        );
    let mut found = codes(&Manifest::parse(&broken).expect("parse"));
    found.sort();
    assert_eq!(
        found,
        [
            "manifest.language-pack.duplicate-target",
            "manifest.language-pack.has-contributions",
            "manifest.language-pack.invalid-file",
            "manifest.language-pack.invalid-locale",
        ]
    );

    let without = "schema = 1\n[plugin]\nid = \"org.devlive.devforge.lang-pack.x\"\nkind = \"language-pack\"\nname = \"lang-pack.x.name\"\nversion = \"1.0.0\"\n";
    assert_eq!(
        codes(&Manifest::parse(without).expect("parse")),
        ["manifest.language-pack.missing"]
    );

    let stray =
        manifest("[language-pack]\nlocale = \"ja\"\nnative-name = \"日本語\"\ntargets = []\n");
    assert!(codes(&stray).contains(&"manifest.language-pack.not-a-language-pack".to_string()));
}
