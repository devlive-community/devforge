use super::{DECLARATION, EXPRESSION, OTHER, STATEMENT, surround_contexts, template_contexts};

/// The contexts where `|` stands in `marked`, with `|` taken out.
fn at(marked: &str) -> Vec<&'static str> {
    let offset = marked.find('|').expect("marker");
    template_contexts(&marked.replace('|', ""), offset)
}

#[test]
fn a_statement_starts_in_a_block_even_above_more_code() {
    assert_eq!(at("class A { void m() { |sout } }"), [STATEMENT]);
    // Typed above a call, which the file without the word still reads as one.
    assert_eq!(
        at("class A { void m() {\n  |sout\n  foo();\n} }"),
        [STATEMENT]
    );
    assert_eq!(at("class A { void m() { a(); |so } }"), [STATEMENT]);
    assert_eq!(at("class A { void m() { if (a) {} |so } }"), [STATEMENT]);
    assert_eq!(at("class A { void m() { if (a) |so } }"), [STATEMENT]);
    assert_eq!(
        at("class A { void m() { if (a) b(); else |so } }"),
        [STATEMENT]
    );
    assert_eq!(at("class A { void m() { for (;;) |so } }"), [STATEMENT]);
    assert_eq!(
        at("class A { void m(int x) { switch (x) { case 1: |so } } }"),
        [STATEMENT]
    );
    assert_eq!(
        at("class A { void m(int x) { switch (x) { case 1 -> |so } } }"),
        [STATEMENT]
    );
    assert_eq!(at("class A { Runnable r = () -> { |so }; }"), [STATEMENT]);
}

#[test]
fn an_expression_is_anywhere_else_in_code() {
    assert_eq!(at("class A { void m() { int x = |so } }"), [EXPRESSION]);
    assert_eq!(at("class A { void m() { f(|so); } }"), [EXPRESSION]);
    assert_eq!(at("class A { void m() { return |so; } }"), [EXPRESSION]);
    assert_eq!(
        at("class A { void m() { for (int i = 0; |so } }"),
        [EXPRESSION]
    );
    assert_eq!(at("class A { int x = |so; }"), [EXPRESSION]);
}

#[test]
fn a_declaration_starts_in_a_class_body() {
    assert_eq!(at("class A { |psvm }"), [DECLARATION]);
    assert_eq!(at("class A {\n  |psvm\n  void m() {}\n}"), [DECLARATION]);
    assert_eq!(at("class A { int x; |ps }"), [DECLARATION]);
    assert_eq!(at("class A { void m() {} |ps }"), [DECLARATION]);
    assert_eq!(at("class A { @Deprecated |ps }"), [DECLARATION]);
    assert_eq!(at("enum E { A, B; |ps }"), [DECLARATION]);
    assert_eq!(at("class A { class B {} |ps }"), [DECLARATION]);
}

#[test]
fn nothing_in_comments_or_strings_and_other_outside_classes() {
    assert!(at("class A { // |sout\n }").is_empty());
    assert!(at("class A { /* |sout */ }").is_empty());
    assert!(at("class A { String s = \"|sout\"; }").is_empty());
    assert_eq!(at("|cl"), [OTHER]);
    assert_eq!(at("package p;\n|cl"), [OTHER]);
    assert_eq!(at("class A {}\n|cl"), [OTHER]);
}

/// The contexts of what is between the two `|` of `text`.
fn around(text: &str) -> Vec<&'static str> {
    let start = text.find('|').expect("start");
    let end = text.rfind('|').expect("end") - 1;
    surround_contexts(&text.replace('|', ""), start, end)
}

#[test]
fn only_whole_statements_or_expressions_are_surrounded() {
    assert_eq!(around("class A { void m() { |a();| b(); } }"), [STATEMENT]);
    assert_eq!(around("class A { void m() { |a(); b();| } }"), [STATEMENT]);
    assert_eq!(
        around("class A { void m() { |// why\n int x = 1; if (x > 0) { b(); }| c(); } }"),
        [STATEMENT]
    );
    assert_eq!(
        around("class A { void m() { if (a) |b();| } }"),
        [STATEMENT]
    );
    assert_eq!(
        around("class A { void m(int x) { switch (x) { case 1: |a(); break;| } } }"),
        [STATEMENT]
    );
    assert_eq!(
        around("class A { void m() { int x = |a + b|; } }"),
        [EXPRESSION]
    );
    assert_eq!(around("class A { void m() { |a()|; } }"), [EXPRESSION]);
    for half in [
        "class A { void m() { |a(); b|(); } }",
        "class A { void m() { |if (a) {| b(); } } }",
        "class A { void m() { x = a |+ b|; } }",
        "class A { void m() { // |a| b\n } }",
        "class A { void m(int x) { switch (x) { |case 1: a();| } } }",
        "class A { void m(int x) { switch (x) { case 1 -> |a();| } } }",
        "class A { |void m() {}| }",
        "class A { void m() { |// only| \n } }",
    ] {
        assert!(around(half).is_empty(), "{half}");
    }
}
