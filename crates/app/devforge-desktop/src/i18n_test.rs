use std::fs;
use std::path::Path;
use std::time::Duration;

use devforge_base::PluginId;
use devforge_i18n::PackTarget;
use devforge_plugin_manager::{InstalledPlugin, LanguagePack, PluginDirs, read_language_pack};
use devforge_plugin_manifest::{Manifest, validate, validate_files};
use devforge_protocol::{Frame, Message, decode, in_proc_pair};
use semver::{Version, VersionReq};

use super::{CHANGED, LocaleInfo, PLATFORM, Translations, negotiate};

fn platform() -> PluginId {
    PluginId::parse(PLATFORM).expect("platform id")
}

fn strings(tags: &[&str]) -> Vec<String> {
    tags.iter().map(ToString::to_string).collect()
}

fn zh_cn(version: &str, messages: &[(&str, &str)]) -> LanguagePack {
    LanguagePack {
        id: PluginId::parse("org.devlive.devforge.lang-pack.zh-cn").expect("id"),
        version: Version::parse("1.0.0").expect("version"),
        locale: "zh-CN".into(),
        native_name: "简体中文".into(),
        targets: vec![PackTarget {
            plugin: platform(),
            version: VersionReq::parse(version).expect("range"),
            messages: messages
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
        }],
    }
}

#[test]
fn negotiates_exact_matches_then_the_same_language_then_english() {
    let available = strings(&["en", "ja", "zh-CN", "zh-TW"]);
    assert_eq!(negotiate(&strings(&["zh-cn"]), &available), "zh-CN");
    assert_eq!(negotiate(&strings(&["zh-Hans-CN"]), &available), "zh-CN");
    assert_eq!(negotiate(&strings(&["zh-Hans"]), &available), "zh-CN");
    assert_eq!(negotiate(&strings(&["zh-Hant-HK"]), &available), "zh-TW");
    assert_eq!(negotiate(&strings(&["zh_HK"]), &available), "zh-TW");
    assert_eq!(negotiate(&strings(&["ja-JP"]), &available), "ja");
    assert_eq!(negotiate(&strings(&["en-US"]), &available), "en");
    assert_eq!(negotiate(&strings(&["fr-FR", "ja"]), &available), "ja");
    assert_eq!(negotiate(&strings(&["fr-FR"]), &available), "en");
    assert_eq!(negotiate(&[], &available), "en");
    // Traditional Chinese readers do not get Simplified Chinese.
    assert_eq!(
        negotiate(&strings(&["zh-TW"]), &strings(&["en", "zh-CN"])),
        "en"
    );
}

#[test]
fn serves_english_until_a_pack_is_installed() {
    let translations = Translations::new(strings(&["zh-Hans-CN"])).expect("translations");
    let state = translations.state();
    assert_eq!(state.locale, "en");
    assert_eq!(
        state.available,
        vec![LocaleInfo {
            locale: "en".into(),
            native_name: "English".into()
        }]
    );
    let bundle = translations.bundle(&platform(), "en");
    assert_eq!(
        bundle.messages.get("app.name").map(String::as_str),
        Some("DevForge")
    );
    assert!(bundle.untranslated.is_empty());
}

#[test]
fn follows_the_system_and_falls_back_to_english_per_key() {
    let translations = Translations::new(strings(&["zh-Hans-CN"])).expect("translations");
    translations.add_pack(zh_cn(">=0.0.0", &[("editor.empty", "没有打开的文件")]));
    let state = translations.state();
    assert_eq!(state.locale, "zh-CN");
    assert_eq!(state.preference, None);
    assert!(state.available.iter().any(|l| l.native_name == "简体中文"));

    let bundle = translations.bundle(&platform(), "zh-CN");
    assert_eq!(
        bundle.messages.get("editor.empty").map(String::as_str),
        Some("没有打开的文件")
    );
    assert_eq!(
        bundle.messages.get("window.close").map(String::as_str),
        Some("Close")
    );
    assert!(bundle.untranslated.contains(&"window.close".to_string()));
}

#[test]
fn ignores_packs_for_other_platform_versions() {
    let translations = Translations::new(strings(&["zh-CN"])).expect("translations");
    translations.add_pack(zh_cn("^999", &[("editor.empty", "没有打开的文件")]));
    let bundle = translations.bundle(&platform(), "zh-CN");
    assert_eq!(
        bundle.messages.get("editor.empty").map(String::as_str),
        Some("No file is open")
    );
}

#[test]
fn a_chosen_locale_wins_over_the_system_and_must_exist() {
    let translations = Translations::new(strings(&["en-US"])).expect("translations");
    translations.add_pack(zh_cn(">=0.0.0", &[]));
    let state = translations
        .set_preference(Some("zh-CN".into()))
        .expect("choose");
    assert_eq!(state.locale, "zh-CN");
    assert_eq!(state.preference.as_deref(), Some("zh-CN"));

    let error = translations
        .set_preference(Some("ko".into()))
        .expect_err("unknown");
    assert_eq!(error.code(), "i18n.locale.unavailable");

    let state = translations.set_preference(None).expect("system");
    assert_eq!(state.locale, "en");
}

#[test]
fn tells_listening_sessions_about_changes() {
    let translations = Translations::new(strings(&["en"])).expect("translations");
    let (page, core) = in_proc_pair();
    translations.listen(core);
    translations.set_preference(None).expect("system");
    let frame = page
        .recv_frame(Some(Duration::from_secs(5)))
        .expect("receive")
        .expect("frame");
    let Frame::Text(text) = frame else {
        panic!("expected a text frame");
    };
    match decode(&text).expect("decode") {
        Message::Notification { method, .. } => assert_eq!(method, CHANGED),
        other => panic!("expected a notification, got {other:?}"),
    }
}

#[test]
fn loads_language_packs_from_a_plugin_directory() {
    let temp = tempfile::tempdir().expect("temp");
    let dirs = PluginDirs::new(temp.path().to_path_buf());
    let pack = temp.path().join("org.devlive.devforge.lang-pack.zh-cn");
    fs::create_dir_all(pack.join("translations")).expect("dir");
    fs::write(
        pack.join("plugin.toml"),
        r#"schema = 1
[plugin]
id = "org.devlive.devforge.lang-pack.zh-cn"
kind = "language-pack"
name = "lang-pack.zh-cn.name"
version = "1.0.0"
[compatibility]
platform = ">=0.1"
[language-pack]
locale = "zh-CN"
native-name = "简体中文"
targets = [
  { plugin = "org.devlive.devforge.platform", version = ">=0.1", file = "translations/platform.json" },
]
"#,
    )
    .expect("manifest");
    fs::write(
        pack.join("translations/platform.json"),
        r#"{"window": {"close": "关闭"}}"#,
    )
    .expect("messages");
    let broken = temp.path().join("org.devlive.devforge.lang-pack.ja");
    fs::create_dir_all(&broken).expect("dir");
    fs::write(broken.join("plugin.toml"), "not toml [").expect("manifest");

    let translations = Translations::new(strings(&["zh-CN"])).expect("translations");
    let problems = translations.load_packs(&dirs);
    assert_eq!(problems.len(), 1, "{problems:?}");
    let bundle = translations.bundle(&platform(), "zh-CN");
    assert_eq!(
        bundle.messages.get("window.close").map(String::as_str),
        Some("关闭")
    );
}

/// The official Simplified Chinese pack, bundled with the application.
#[test]
fn the_bundled_chinese_pack_translates_every_platform_message() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../plugins/lang-pack-zh-cn");
    let text = fs::read_to_string(dir.join("plugin.toml")).expect("manifest");
    let manifest = Manifest::parse(&text).expect("parse");
    assert!(validate(&manifest).is_empty(), "{:?}", validate(&manifest));
    let files = validate_files(&manifest, &|path| dir.join(path).is_file());
    assert!(files.is_empty(), "{files:?}");

    let pack = read_language_pack(&InstalledPlugin {
        manifest,
        location: dir,
    })
    .expect("pack");
    assert_eq!(pack.locale, "zh-CN");
    let translations = Translations::new(strings(&["zh-Hans-CN"])).expect("translations");
    translations.add_pack(pack);
    assert_eq!(translations.state().locale, "zh-CN");

    let bundle = translations.bundle(&platform(), "zh-CN");
    assert!(
        bundle.untranslated.is_empty(),
        "untranslated: {:?}",
        bundle.untranslated
    );
    let coverage = translations.coverage("zh-CN");
    assert!(
        coverage.iter().all(|c| c.mismatched.is_empty()),
        "placeholders differ: {coverage:?}"
    );
}
