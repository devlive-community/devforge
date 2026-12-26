use super::{resolve, split_fragment};

#[test]
fn references_resolve_against_their_base() {
    let base = "https://example.com/schemas/a/root.json#/x";
    assert_eq!(
        resolve(base, "#/definitions/b"),
        "https://example.com/schemas/a/root.json#/definitions/b"
    );
    assert_eq!(
        resolve(base, "other.json"),
        "https://example.com/schemas/a/other.json"
    );
    assert_eq!(
        resolve(base, "../b/c.json#/d"),
        "https://example.com/schemas/b/c.json#/d"
    );
    assert_eq!(resolve(base, "/top.json"), "https://example.com/top.json");
    assert_eq!(
        resolve(base, "//cdn.example.org/s.json"),
        "https://cdn.example.org/s.json"
    );
    assert_eq!(resolve(base, "urn:x:y"), "urn:x:y");
    assert_eq!(resolve(base, ""), "https://example.com/schemas/a/root.json");
    assert_eq!(
        resolve("file:///home/me/p/a.json", "./s/b.json"),
        "file:///home/me/p/s/b.json"
    );
    assert_eq!(
        resolve("file:///home/me/p/a.json", "../../x.json"),
        "file:///home/x.json"
    );
}

#[test]
fn fragments_are_split_and_decoded() {
    assert_eq!(
        split_fragment("a.json#/definitions/a%20b"),
        ("a.json", "/definitions/a b".to_string())
    );
    assert_eq!(split_fragment("a.json"), ("a.json", String::new()));
    assert_eq!(split_fragment("#name"), ("", "name".to_string()));
}
