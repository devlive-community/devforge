use devforge_base::PluginId;
use semver::{Version, VersionReq};

use crate::{PackTarget, Source, TranslationCatalog, parse_messages, placeholders};

fn id(name: &str) -> PluginId {
    PluginId::parse(&format!("org.devlive.devforge.{name}")).expect("id")
}

fn msgs(json: &str) -> crate::Messages {
    parse_messages(json).expect("messages")
}

fn catalog() -> TranslationCatalog {
    let mut catalog = TranslationCatalog::new();
    catalog.add_target(
        id("maven"),
        Version::new(1, 4, 0),
        msgs(r#"{"action": {"reload": "Reload", "run": "Run {goal}"}, "title": "Maven", "extra": "Extra"}"#),
    );
    catalog.add_pack(
        id("lang-pack.zh-cn"),
        Version::new(1, 0, 0),
        "zh-CN",
        vec![PackTarget {
            plugin: id("maven"),
            version: VersionReq::parse("^1.3").expect("req"),
            messages: msgs(
                r#"{"action.reload": "重新加载", "action.run": "运行 {target}", "stale": "旧"}"#,
            ),
        }],
    );
    catalog.add_plugin_locale(
        id("maven"),
        "zh-CN",
        msgs(r#"{"title": "Maven 构建", "action.reload": "刷新"}"#),
    );
    catalog
}

#[test]
fn layers_overrides_packs_plugin_files_and_source() {
    let mut catalog = catalog();
    let bundle = catalog.bundle(&id("maven"), "zh-CN");
    assert_eq!(
        bundle.messages["action.reload"], "重新加载",
        "pack before plugin file"
    );
    assert_eq!(
        bundle.messages["title"], "Maven 构建",
        "plugin file fills gaps"
    );
    assert_eq!(bundle.messages["extra"], "Extra", "source language last");
    assert_eq!(bundle.untranslated, ["extra"]);
    assert!(!bundle.messages.contains_key("stale"));

    catalog.set_override(id("maven"), "zh-CN", msgs(r#"{"action.reload": "重载"}"#));
    assert_eq!(
        catalog.bundle(&id("maven"), "zh-CN").messages["action.reload"],
        "重载"
    );
    assert_eq!(
        catalog.source_of(&id("maven"), "zh-CN", "action.reload"),
        Some(Source::User)
    );
    assert_eq!(
        catalog.source_of(&id("maven"), "zh-CN", "extra"),
        Some(Source::SourceLanguage)
    );

    // zh-TW falls back to zh, never to a sibling region.
    assert_eq!(
        catalog.bundle(&id("maven"), "zh-TW").messages["action.reload"],
        "Reload"
    );
    assert_eq!(catalog.locales(), ["en", "zh-CN"]);
    assert!(catalog.bundle(&id("maven"), "en").untranslated.is_empty());
}

#[test]
fn version_ranges_preferences_and_coverage() {
    let mut catalog = catalog();
    // A newer pack for the same locale wins unless the user prefers the other.
    catalog.add_pack(
        id("community.zh"),
        Version::new(2, 0, 0),
        "zh-CN",
        vec![PackTarget {
            plugin: id("maven"),
            version: VersionReq::parse("*").expect("req"),
            messages: msgs(r#"{"action.reload": "重新载入"}"#),
        }],
    );
    assert_eq!(
        catalog.bundle(&id("maven"), "zh-CN").messages["action.reload"],
        "重新载入"
    );
    catalog.set_preferred("zh-CN", vec![id("lang-pack.zh-cn")]);
    assert_eq!(
        catalog.bundle(&id("maven"), "zh-CN").messages["action.reload"],
        "重新加载"
    );

    let coverage = &catalog.coverage("zh-CN")[0];
    assert_eq!((coverage.total, coverage.translated), (4, 3));
    assert_eq!(coverage.mismatched, ["action.run"]);

    // The official pack only covers maven ^1.3.
    catalog.remove_pack(&id("community.zh"));
    catalog.add_target(
        id("maven"),
        Version::new(2, 0, 0),
        msgs(r#"{"action.reload": "Reload"}"#),
    );
    assert_eq!(
        catalog.bundle(&id("maven"), "zh-CN").messages["action.reload"],
        "刷新"
    );
    catalog.remove_target(&id("maven"));
    assert!(catalog.bundle(&id("maven"), "zh-CN").messages.is_empty());
}

#[test]
fn parses_messages_and_placeholders() {
    assert_eq!(
        parse_messages(r#"{"a": 1}"#).expect_err("number").code(),
        "i18n.messages.not-text"
    );
    assert_eq!(
        parse_messages("[]").expect_err("array").code(),
        "i18n.messages.not-an-object"
    );
    let names: Vec<_> = placeholders(
        "{count, plural, one {# file in {dir}} other {# files}} by {user} '{literal}'",
    )
    .into_iter()
    .collect();
    assert_eq!(names, ["count", "user"]);
}
