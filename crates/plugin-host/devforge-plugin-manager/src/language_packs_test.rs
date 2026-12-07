use std::fs;
use std::path::Path;

use devforge_plugin_manifest::Manifest;

use super::read_language_pack;
use crate::snapshot::InstalledPlugin;

const MANIFEST: &str = r#"
schema = 1
[plugin]
id = "org.devlive.devforge.lang-pack.zh-cn"
kind = "language-pack"
name = "lang-pack.zh-cn.name"
version = "1.2.0"
[compatibility]
platform = "^0.1"
[language-pack]
locale = "zh-CN"
native-name = "简体中文"
targets = [
  { plugin = "org.devlive.devforge.platform", version = "^0.1", file = "translations/platform.json" },
]
"#;

fn installed(dir: &Path, manifest: &str) -> InstalledPlugin {
    InstalledPlugin {
        manifest: Manifest::parse(manifest).expect("manifest"),
        location: dir.to_path_buf(),
    }
}

#[test]
fn reads_the_message_files_of_every_target() {
    let temp = tempfile::tempdir().expect("temp");
    fs::create_dir_all(temp.path().join("translations")).expect("dir");
    fs::write(
        temp.path().join("translations/platform.json"),
        r#"{"app": {"empty": "没有打开的项目"}}"#,
    )
    .expect("write");

    let pack = read_language_pack(&installed(temp.path(), MANIFEST)).expect("pack");
    assert_eq!(pack.id.as_str(), "org.devlive.devforge.lang-pack.zh-cn");
    assert_eq!(pack.version.to_string(), "1.2.0");
    assert_eq!(pack.locale, "zh-CN");
    assert_eq!(pack.native_name, "简体中文");
    assert_eq!(pack.targets.len(), 1);
    assert_eq!(
        pack.targets[0].plugin.as_str(),
        "org.devlive.devforge.platform"
    );
    assert_eq!(
        pack.targets[0]
            .messages
            .get("app.empty")
            .map(String::as_str),
        Some("没有打开的项目")
    );
}

#[test]
fn fails_on_missing_or_malformed_files() {
    let temp = tempfile::tempdir().expect("temp");
    let missing = read_language_pack(&installed(temp.path(), MANIFEST)).expect_err("missing");
    assert_eq!(missing.code(), "plugin.language-pack.file-invalid");

    fs::create_dir_all(temp.path().join("translations")).expect("dir");
    fs::write(temp.path().join("translations/platform.json"), "[1]").expect("write");
    let malformed = read_language_pack(&installed(temp.path(), MANIFEST)).expect_err("malformed");
    assert_eq!(malformed.code(), "plugin.language-pack.file-invalid");
}

#[test]
fn refuses_files_outside_the_plugin() {
    let temp = tempfile::tempdir().expect("temp");
    let escaping = MANIFEST.replace("translations/platform.json", "../platform.json");
    let error = read_language_pack(&installed(temp.path(), &escaping)).expect_err("outside");
    assert_eq!(error.code(), "plugin.package.path-invalid");
}

#[test]
fn refuses_plugins_that_are_not_language_packs() {
    let temp = tempfile::tempdir().expect("temp");
    let plugin = r#"
schema = 1
[plugin]
id = "org.devlive.devforge.maven"
name = "plugin.maven.name"
version = "1.0.0"
[compatibility]
platform = "^0.1"
"#;
    let error = read_language_pack(&installed(temp.path(), plugin)).expect_err("not a pack");
    assert_eq!(error.code(), "plugin.language-pack.not-a-pack");
}
