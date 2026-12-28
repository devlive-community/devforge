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
fn a_program_is_there_for_at_least_one_kind_of_computer() {
    let plugin = manifest("runtime = \"process\"\nentry = \"bin/{target}/devforge-maven{exe}\"\n");
    let missing = |present: &'static str| validate_files(&plugin, &|path| path == present).len();
    assert_eq!(missing("bin/aarch64-apple-darwin/devforge-maven"), 0);
    assert_eq!(missing("bin/x86_64-pc-windows-msvc/devforge-maven.exe"), 0);
    // As Windows would not find it.
    assert_eq!(missing("bin/x86_64-pc-windows-msvc/devforge-maven"), 1);
    assert_eq!(missing("bin/{target}/devforge-maven{exe}"), 1);
}

#[test]
fn an_icon_is_a_name_or_a_file() {
    let plugin = manifest(
        r#"
[[actions]]
id = "a"
command = "org.devlive.devforge.maven.a"
text = "t"
icon = "wrench"
[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "one"
icon = "file-search"
[[extensions."org.devlive.devforge.platform.toolWindow"]]
id = "two"
icon = "icons/two.svg"
"#,
    );
    let missing: Vec<_> = validate_files(&plugin, &|_| false)
        .into_iter()
        .map(|d| d.problem.to_string())
        .collect();
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert!(missing[0].contains("icons/two.svg"), "{missing:?}");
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

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[test]
fn accepts_resources_and_picks_the_platform_declaration() {
    let m = manifest(&format!(
        r#"
runtime = "process"
entry = "bin/maven"
[[resources]]
id = "jdtls"
version = "1.40.0"
kind = "archive"
url = "https://download.devlive.org/mirror/jdtls/1.40.0/jdtls.tar.gz"
mirrors = ["@settings:resources.mirrors", "https://github.com/eclipse/jdtls.tar.gz"]
sha256 = "{SHA}"
size = 52428800
license = "EPL-2.0"
requires = ["@toolchain:jdk>=21"]
[[resources]]
id = "jdtls"
version = "1.40.0"
kind = "file"
platform = "windows-x86_64"
url = "https://download.devlive.org/jdtls.exe"
sha256 = "{SHA}"
size = 10
"#
    ));
    assert!(codes(&m).is_empty(), "{:?}", codes(&m));
    let any = m.resource("jdtls", "linux-x86_64").expect("any");
    assert_eq!(any.platform, "any");
    assert_eq!(any.kind, crate::ResourceKind::Archive);
    let windows = m.resource("jdtls", "windows-x86_64").expect("windows");
    assert_eq!(windows.kind, crate::ResourceKind::File);
    assert!(m.resource("other", "linux-x86_64").is_none());
    assert_eq!(
        crate::archive_format("https://x.org/a.ZIP?x=1"),
        Some("zip")
    );
    assert_eq!(crate::archive_format("https://x.org/a.tgz"), Some("tar.gz"));
    assert_eq!(crate::archive_format("https://x.org/a.rar"), None);
}

#[test]
fn reports_malformed_resources() {
    let m = manifest(&format!(
        r#"
runtime = "process"
entry = "bin/maven"
[[resources]]
id = "1bad"
version = "a/b"
kind = "archive"
platform = "plan9-mips"
url = "http://example.org/x.rar"
mirrors = ["ftp://example.org/x"]
sha256 = "ABC"
size = 0
[[resources]]
id = "dup"
version = "1"
kind = "file"
url = "https://example.org/a"
sha256 = "{SHA}"
size = 1
[[resources]]
id = "dup"
version = "1"
kind = "file"
url = "https://example.org/a"
sha256 = "{SHA}"
size = 1
"#
    ));
    let mut found = codes(&m);
    found.sort();
    assert_eq!(
        found,
        [
            "manifest.resource.duplicate",
            "manifest.resource.empty",
            "manifest.resource.invalid-id",
            "manifest.resource.invalid-platform",
            "manifest.resource.invalid-sha256",
            "manifest.resource.invalid-url",
            "manifest.resource.invalid-url",
            "manifest.resource.invalid-version",
            "manifest.resource.unknown-archive",
        ]
    );
}

#[test]
fn settings_versions_start_at_one() {
    let m = manifest("[settings]\nschema = \"s.json\"\nversion = 3\n");
    assert_eq!(m.settings_version(), Some(3));
    let m = manifest("[settings]\nschema = \"s.json\"\nversion = 0\n");
    assert!(codes(&m).contains(&"manifest.settings.invalid-version".to_string()));
    assert_eq!(manifest("").settings_version(), None);
}

#[test]
fn settings_may_be_written_in_the_manifest() {
    let m = manifest(
        r#"
[settings]
page = { title = "settings.page" }
[[settings.properties]]
key = "runtime"
type = "string"
enum = ["ask", "local"]
default = "ask"
title = "settings.runtime"
[[settings.properties]]
key = "javaHome"
type = "string"
default = ""
x-order = 9
"#,
    );
    assert!(codes(&m).is_empty(), "{:?}", codes(&m));
    let schema = m.inline_settings_schema().expect("schema");
    assert_eq!(schema["type"], "object");
    assert_eq!(schema["properties"]["runtime"]["x-order"], 0);
    assert_eq!(schema["properties"]["runtime"]["default"], "ask");
    assert!(schema["properties"]["runtime"].get("key").is_none());
    assert_eq!(schema["properties"]["javaHome"]["x-order"], 9);
    assert!(validate_files(&m, &|_| false).is_empty());
}

#[test]
fn settings_need_a_schema_or_well_formed_properties() {
    let neither = manifest("[settings]\nversion = 1\n");
    assert_eq!(codes(&neither), ["manifest.settings.schema-or-properties"]);
    let both = manifest(
        "[settings]\nschema = \"s.json\"\n[[settings.properties]]\nkey = \"a\"\ntype = \"string\"\n",
    );
    assert_eq!(codes(&both), ["manifest.settings.schema-or-properties"]);
    let bad = manifest(
        r#"
[settings]
[[settings.properties]]
key = "a"
type = "string"
[[settings.properties]]
key = "a"
type = "string"
[[settings.properties]]
key = "1x"
type = "string"
[[settings.properties]]
key = "b"
"#,
    );
    assert_eq!(
        codes(&bad),
        [
            "manifest.settings.duplicate-key",
            "manifest.settings.invalid-key",
            "manifest.settings.missing-type"
        ]
    );
}
