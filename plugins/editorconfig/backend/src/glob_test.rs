use super::is_about;

#[test]
fn patterns_are_about_the_files_they_name() {
    for (pattern, about, not) in [
        ("*", &["a", "x/y.txt", ".env"][..], &[][..]),
        ("*.rs", &["a.rs", "x/y/a.rs"], &["a.rs.bk", "rs"]),
        ("/*.rs", &["a.rs"], &["x/a.rs"]),
        ("src/*.rs", &["src/a.rs"], &["src/x/a.rs", "x/src/a.rs"]),
        ("src/**.rs", &["src/a.rs", "src/x/a.rs"], &["a.rs"]),
        ("src/**/a.rs", &["src/a.rs", "src/x/y/a.rs"], &["src/b.rs"]),
        ("a?.md", &["ab.md"], &["a.md", "a/.md"]),
        ("[ab].c", &["a.c", "x/b.c"], &["c.c"]),
        ("[!ab].c", &["c.c"], &["a.c"]),
        ("[a-c]1", &["b1"], &["d1"]),
        ("*.{js,ts}", &["a.js", "x/a.ts"], &["a.jsx", "a."]),
        (
            "{package.json,*.{yml,yaml}}",
            &["package.json", "a.yaml"],
            &["a.json"],
        ),
        (
            "f{1..12}.txt",
            &["f1.txt", "f12.txt"],
            &["f13.txt", "f.txt"],
        ),
        ("{only}.a", &["{only}.a"], &["only.a"]),
        ("a\\*b", &["a*b"], &["axb"]),
        ("[x", &["[x"], &["x"]),
        ("{x", &["{x"], &["x"]),
        ("Makefile", &["Makefile", "x/Makefile"], &["makefile"]),
    ] {
        for path in about {
            assert!(is_about(pattern, path), "{pattern} is about {path}");
        }
        for path in not {
            assert!(!is_about(pattern, path), "{pattern} is not about {path}");
        }
    }
}

#[test]
fn a_pattern_that_would_take_forever_ends() {
    let pattern = "**a".repeat(30);
    assert!(!is_about(&pattern, &"a".repeat(200).replace("aa", "ab")));
}
