use super::*;

const TEXT: &str =
    "package shop\n\nfun main() {\n}\n\nclass CartTest {\n    @Test\n    fun `is free`() {}\n}\n";

fn sample() -> Source {
    source::of(Path::new("/w/Cart.kt"), TEXT).expect("Kotlin")
}

#[test]
fn lines_run_what_is_declared_on_them() {
    let source = sample();
    assert_eq!(
        places(RUN, &source),
        [json!({ "line": 2, "name": "CartKt" })]
    );
    assert_eq!(
        places(TESTS, &source),
        [
            json!({ "line": 5, "name": "CartTest", "location": { "class": "shop.CartTest" } }),
            json!({ "line": 7, "name": "CartTest.is free",
                "location": { "class": "shop.CartTest", "method": "is free" } }),
        ]
    );
    assert_eq!(
        produce_main(&source, 7),
        Some(json!({ "name": "CartKt", "options": { "mainClass": "shop.CartKt" } }))
    );
    let test = produce_test(&source, 6).expect("test");
    assert_eq!(test["options"]["methodName"], "is free");
    let class = produce_test(&source, 5).expect("class");
    assert_eq!(
        class["options"],
        json!({ "scope": "class", "className": "shop.CartTest" })
    );
    assert!(source::of(Path::new("/w/build.gradle.kts"), TEXT).is_none());
}

#[test]
fn the_users_server_comes_first() {
    let dir = tempfile::tempdir().expect("folder");
    let own = dir.path().join("kotlin-lsp.sh");
    std::fs::write(&own, "").expect("file");
    let found = || Some(PathBuf::from("/bin/kotlin-lsp"));
    let chosen = start_server(&format!(" {} ", own.display()), found())
        .expect("own")
        .expect("one");
    assert_eq!(chosen["command"], json!(own));
    assert_eq!(
        start_server("", found()).expect("found").expect("one")["command"],
        "/bin/kotlin-lsp"
    );
    assert_eq!(start_server("", None).expect("none"), None);
    let missing = start_server("/none", found()).expect_err("missing");
    assert_eq!(missing.code(), "kotlin.server-missing");
}
