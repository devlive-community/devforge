use super::*;

/// The texts `pattern` finds in `code`.
fn found(pattern: &str, code: &str) -> Vec<String> {
    let pattern = Pattern::parse(pattern).expect("a pattern");
    let root = devforge_java_parser::parse(code).syntax();
    let found = pattern.find(&root);
    found
        .iter()
        .map(|f| code[f.span.start..f.span.end].to_string())
        .collect()
}

fn body(code: &str) -> String {
    format!("class A {{ void m() {{ {code} }} }}")
}

fn replaced(pattern: &str, template: &str, code: &str) -> String {
    let pattern = Pattern::parse(pattern).expect("a pattern");
    let template = Template::parse(template, &pattern).expect("a template");
    let mut text = code.to_string();
    let root = devforge_java_parser::parse(code).syntax();
    for found in pattern.find(&root).iter().rev() {
        text.replace_range(
            found.span.start..found.span.end,
            &template.fill(code, found),
        );
    }
    text
}

#[test]
fn finds_expressions() {
    let code = body("a.equals(\"x\"); b . equals( /* c */ \"x\" ); c.d().equals(e); equals(f);");
    assert_eq!(
        found("$a$.equals(\"x\")", &code),
        ["a.equals(\"x\")", "b . equals( /* c */ \"x\" )"]
    );
    assert_eq!(found("$a$.equals($b$)", &code).len(), 3);
    assert_eq!(found("$a:[a-z]$.equals($b$)", &code).len(), 2);
    assert_eq!(
        found("$a$ == $a$", &body("x = b.c == b . c; y = b == c;")),
        ["b.c == b . c"]
    );
    assert_eq!(
        found("new $T$($a...$)", &body("f(new X(1, 2)); new Y();")),
        ["new X(1, 2)", "new Y()"]
    );
    assert_eq!(found("($T$) $x$", &body("a = (String) b;")), ["(String) b"]);
}

#[test]
fn many_stand_for_any_number() {
    let code = body("f(); f(1); f(1, 2); f(1, 2, 3); g(1);");
    assert_eq!(found("f($a...$)", &code).len(), 4);
    assert_eq!(
        found("f($a...$, $b$)", &code),
        ["f(1)", "f(1, 2)", "f(1, 2, 3)"]
    );
    assert_eq!(
        found("f(1, $a...$)", &code),
        ["f(1)", "f(1, 2)", "f(1, 2, 3)"]
    );
    assert_eq!(
        found("f($a...$, 2, $b...$)", &code),
        ["f(1, 2)", "f(1, 2, 3)"]
    );
}

#[test]
fn finds_statements() {
    let code = body(
        "if (a != null) { a.b(); } if (a != null) { c(); d(); } else { } lock(); x(); y(); unlock(); return;",
    );
    assert_eq!(
        found("if ($a$ != null) { $s...$; }", &code),
        ["if (a != null) { a.b(); }"]
    );
    assert_eq!(found("if ($a$ != null) { $a$.b(); }", &code).len(), 1);
    assert_eq!(
        found("lock(); $s...$; unlock();", &code),
        ["lock(); x(); y(); unlock();"]
    );
    assert_eq!(found("x(); $s$;", &code), ["x(); y();"]);
    assert_eq!(
        found(
            "for ($T$ $i$ : $all$) { $s...$; }",
            &body("for (final int a : b) { }")
        )
        .len(),
        1
    );
}

#[test]
fn finds_members() {
    let code = "class A { /** Doc. */ @Autowired private B b; @Autowired(required = false) C c; private D d = null; void m() throws E { int e; } }";
    assert_eq!(
        found("@Autowired $T$ $name$;", code),
        ["@Autowired private B b;"]
    );
    assert_eq!(found("private $T$ $name$;", code).len(), 1);
    // As many parameters as there are.
    let code = "class A { @Get void a() { x(); } @Get void b(int c, D d) { } void e(int f) { } }";
    let pattern = "@Get void $m$($p...$) { $s...$; }";
    assert_eq!(found(pattern, code).len(), 2);
    assert_eq!(
        replaced(pattern, "@Get void $m$(Log l, $p...$) { $s...$; }", code),
        "class A { @Get void a(Log l) { x(); } @Get void b(Log l, int c, D d) { } void e(int f) { } }"
    );
    let code = "class A { void m() throws E { int e; } }";
    // As a field and as a variable.
    assert_eq!(found("int $name$;", code), ["int e;"]);
    assert_eq!(found("void $m$() throws $E$ { $s...$; }", code).len(), 1);
}

#[test]
fn says_why_a_pattern_is_none() {
    for (pattern, code) in [
        ("", "patterns.empty"),
        ("$a$", "patterns.everything"),
        ("$a$;", "patterns.everything"),
        ("f(", "patterns.not-java"),
        ("} void b() {", "patterns.not-java"),
        ("} } class B { void b() {", "patterns.not-java"),
        ("f($a:(*$)", "patterns.regex-invalid"),
        ("f($a$, $a...$)", "patterns.variable-twice"),
    ] {
        let error = Pattern::parse(pattern).expect_err(pattern);
        assert_eq!(error.code(), code, "{pattern}");
    }
    let pattern = Pattern::parse("f($a$)").expect("a pattern");
    assert_eq!(
        Template::parse("$b$", &pattern).expect_err("no b").code(),
        "patterns.variable-unknown"
    );
}

#[test]
fn replaces() {
    let to = |pattern, template, code| replaced(pattern, template, &body(code));
    assert_eq!(
        to(
            "$a$.equals($b$)",
            "Objects.equals($a$, $b$)",
            "x(a + b.equals(c.d()));"
        ),
        body("x(a + Objects.equals(b, c.d()));")
    );
    // Parentheses where the meaning would change.
    assert_eq!(
        to("f($a$)", "$a$.g()", "f(a + b); f(c);"),
        body("(a + b).g(); c.g();")
    );
    assert_eq!(
        to("f($a$)", "$a$ + 1", "x = f(a) * 2; y = f(b);"),
        body("x = (a + 1) * 2; y = b + 1;")
    );
    assert_eq!(
        to("f($a...$, $b$)", "g($b$, $a...$)", "f(1, 2, 3); f(4);"),
        body("g(3, 1, 2); g(4);")
    );
    assert_eq!(
        replaced(
            "a();",
            "if (b) {\n  a();\n}",
            "class A {\n  void m() {\n    a();\n  }\n}"
        ),
        "class A {\n  void m() {\n    if (b) {\n      a();\n    }\n  }\n}"
    );
    // A `$` in a string or a name is no variable.
    assert_eq!(
        to("f($a$)", "g(\"$a$\", b$c$)", "f(1);"),
        body("g(\"$a$\", b$c$);")
    );
}
