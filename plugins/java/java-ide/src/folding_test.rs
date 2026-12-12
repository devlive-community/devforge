use devforge_java_parser::parse;

use super::folds;

/// The texts the folds of `text` cover.
fn folded(text: &str) -> Vec<&str> {
    folds(&parse(text).syntax())
        .into_iter()
        .map(|span| &text[span.start as usize..span.end as usize])
        .collect()
}

#[test]
fn bodies_fold_up_to_their_closing_brace() {
    let text = "class A {\n  void m() {\n    run();\n  }\n  void n() { }\n}\n";
    assert_eq!(
        folded(text),
        [
            "{\n  void m() {\n    run();\n  }\n  void n() { }\n",
            "{\n    run();\n  ",
        ],
        "one line blocks do not fold"
    );
}

#[test]
fn comments_over_lines_and_runs_of_imports_fold() {
    let text = "import a.B;\nimport static c.D.*;\n\nimport e.F;\n/**\n * Doc.\n */\nclass A { /* one */ }\n";
    assert_eq!(
        folded(text),
        [
            "import a.B;\nimport static c.D.*;\n\nimport e.F;",
            "/**\n * Doc.\n */"
        ]
    );
    assert!(
        folded("import a.B;\nclass A {}").is_empty(),
        "a lone import"
    );
}

#[test]
fn array_initializers_and_switches_fold() {
    let text = "class A {\n  int[] a = {\n    1 };\n  void m(int x) { switch (x) {\n    default -> {}\n  } }\n}";
    let folds = folded(text);
    assert!(folds.contains(&"{\n    1 "), "{folds:?}");
    assert!(folds.contains(&"{\n    default -> {}\n  "), "{folds:?}");
}
