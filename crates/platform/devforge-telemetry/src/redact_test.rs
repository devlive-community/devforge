use super::{redact, redact_frames, redact_location};

#[test]
fn messages_lose_paths_and_quoted_text() {
    assert_eq!(
        redact("cannot open /Users/someone/acme/Secret.java: denied"),
        "cannot open <path> denied"
    );
    assert_eq!(
        redact(r#"unexpected token "password=hunter2" in C:\work\a.txt"#),
        "unexpected token \"…\" in <path>"
    );
    assert_eq!(
        redact("index out of bounds: the len is 3 but the index is 5"),
        "index out of bounds: the len is 3 but the index is 5"
    );
    assert_eq!(redact("don't panic `secret`"), "don't panic `…`");
    assert_eq!(redact("unclosed 'tail of a secret"), "unclosed '…");
    assert_eq!(redact(&"x".repeat(1000)).chars().count(), 300);
}

#[test]
fn locations_keep_only_source_and_crate_paths() {
    assert_eq!(
        redact_location("crates/app/devforge-desktop/src/lib.rs"),
        "crates/app/devforge-desktop/src/lib.rs"
    );
    assert_eq!(
        redact_location(
            "/Users/someone/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/tokio-1.40.0/src/runtime/mod.rs"
        ),
        "tokio-1.40.0/src/runtime/mod.rs"
    );
    assert_eq!(
        redact_location("/rustc/abc123/library/core/src/option.rs"),
        "library/core/src/option.rs"
    );
    assert_eq!(redact_location("/Users/someone/acme/build.rs"), "<path>");
}

#[test]
fn frames_keep_function_names() {
    let backtrace = "   0: devforge_desktop::start\n             at ./crates/app/devforge-desktop/src/lib.rs:12:5\n   1: acme::secret\n             at /home/someone/acme/src/main.rs:3:1\n   2: std::rt::lang_start\n";
    assert_eq!(
        redact_frames(backtrace),
        [
            "devforge_desktop::start @ crates/app/devforge-desktop/src/lib.rs:12:5",
            "acme::secret @ <path>",
            "std::rt::lang_start"
        ]
    );
}
