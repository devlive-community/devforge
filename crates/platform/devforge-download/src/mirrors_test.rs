use super::{MirrorRule, Mirrors, Source, presets};

fn rule(from: &str, to: &str) -> MirrorRule {
    MirrorRule {
        from: from.into(),
        to: to.into(),
    }
}

fn urls(sources: &[Source]) -> Vec<(&str, bool)> {
    sources.iter().map(|s| (s.url.as_str(), s.mirror)).collect()
}

const MAVEN: &str =
    "https://archive.apache.org/dist/maven/maven-3/3.9.9/binaries/apache-maven-3.9.9-bin.tar.gz";

#[test]
fn the_presets_parse_and_rewrite_known_hosts() {
    let ids: Vec<&str> = presets().iter().map(|p| p.id.as_str()).collect();
    assert_eq!(ids, ["huaweicloud", "aliyun", "tencent", "tuna"]);
    for preset in presets() {
        for rule in &preset.rules {
            assert!(
                rule.from.starts_with("https://") && rule.from.ends_with('/'),
                "{rule:?}"
            );
            assert!(
                rule.to.starts_with("https://") && rule.to.ends_with('/'),
                "{rule:?}"
            );
        }
    }
    let mirrors = Mirrors::default().with_preset("huaweicloud");
    let sources = mirrors.sources(MAVEN, true).expect("sources");
    assert_eq!(
        urls(&sources),
        [
            (
                "https://mirrors.huaweicloud.com/apache/maven/maven-3/3.9.9/binaries/apache-maven-3.9.9-bin.tar.gz",
                true
            ),
            (MAVEN, false),
        ]
    );
    assert!(Mirrors::default().with_preset("nope").preset.is_empty());
}

#[test]
fn presets_apply_only_to_verified_downloads_and_custom_rules_always() {
    let mirrors = Mirrors {
        custom: vec![rule(
            "https://archive.apache.org/dist/",
            "https://nexus.corp/apache/",
        )],
        ..Mirrors::default()
    }
    .with_preset("aliyun");
    let unverified = mirrors.sources(MAVEN, false).expect("sources");
    assert_eq!(
        urls(&unverified)[0].0,
        "https://nexus.corp/apache/maven/maven-3/3.9.9/binaries/apache-maven-3.9.9-bin.tar.gz"
    );
    assert_eq!(unverified.len(), 2);
    let verified = mirrors.sources(MAVEN, true).expect("sources");
    assert_eq!(verified.len(), 3, "custom, preset, original");
    assert!(
        verified[1]
            .url
            .starts_with("https://mirrors.aliyun.com/apache/")
    );
}

#[test]
fn the_longest_prefix_wins() {
    let mirrors = Mirrors {
        custom: vec![
            rule("https://a.test/", "https://m.test/all/"),
            rule("https://a.test/jdk/", "https://m.test/jdk/"),
        ],
        ..Mirrors::default()
    };
    let sources = mirrors
        .sources("https://a.test/jdk/21.tar.gz", false)
        .expect("sources");
    assert_eq!(urls(&sources)[0], ("https://m.test/jdk/21.tar.gz", true));
}

#[test]
fn mirrors_only_has_no_original_and_needs_a_rule() {
    let mirrors = Mirrors {
        custom: vec![rule("https://a.test/", "https://m.test/")],
        only: true,
        ..Mirrors::default()
    };
    assert_eq!(
        urls(&mirrors.sources("https://a.test/x", false).expect("sources")),
        [("https://m.test/x", true)]
    );
    let error = mirrors
        .sources("https://b.test/x", false)
        .expect_err("no rule");
    assert_eq!(error.code(), "download.no-mirror");
}
