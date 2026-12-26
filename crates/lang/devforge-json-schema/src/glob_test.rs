use super::{matches, matches_any};

#[test]
fn names_paths_and_exclusions() {
    assert!(matches("package.json", "/p/app/package.json"));
    assert!(!matches("package.json", "/p/app/package.json.bak"));
    assert!(matches("tsconfig*.json", "/p/tsconfig.base.json"));
    assert!(matches("*.schema.json", "/p/a.schema.json"));
    assert!(!matches("*.json", "/p/a.jsonc"));
    assert!(matches(".config/settings.json", "/p/.config/settings.json"));
    assert!(!matches(".config/settings.json", "/p/config/settings.json"));
    assert!(matches(
        "**/.github/workflows/*.yml",
        "/p/.github/workflows/ci.yml"
    ));
    assert!(!matches(
        "**/.github/workflows/*.yml",
        "/p/.github/workflows/sub/ci.yml"
    ));
    assert!(matches("/p/**/conf/*.json", "/p/a/b/conf/x.json"));
    assert!(matches("a?c.json", "/abc.json"));
    assert!(matches(
        "**/*.json",
        "C:\\work\\a.json".replace('\\', "/").as_str()
    ));
    let patterns = vec!["*.json".to_string(), "!package-lock.json".to_string()];
    assert!(matches_any(&patterns, "/p/a.json"));
    assert!(!matches_any(&patterns, "/p/package-lock.json"));
    assert!(!matches_any(&[], "/p/a.json"));
}
