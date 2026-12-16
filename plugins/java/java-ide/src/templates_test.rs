use super::{DECLARATION, EXPRESSION, OTHER, STATEMENT, template_contexts};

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
