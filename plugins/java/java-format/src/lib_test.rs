use super::{Declined, JavaStyle, format};

#[test]
fn declines_text_with_syntax_errors() {
    assert_eq!(
        format("class A {", &JavaStyle::default()),
        Err(Declined::SyntaxErrors)
    );
}

fn fmt(source: &str) -> String {
    format(source, &JavaStyle::default()).expect("formats")
}

#[test]
fn members_and_statements_go_one_a_line_indented() {
    let source = "package p;\nimport a.B;\nclass A{int x;void f(){if(x>0){x--;}else{x++;}}}";
    assert_eq!(
        fmt(source),
        "package p;\nimport a.B;\nclass A {\n    int x;\n    void f() {\n        if (x > 0) {\n            x--;\n        } else {\n            x++;\n        }\n    }\n}\n"
    );
}

fn fmt_with(source: &str, style: JavaStyle) -> String {
    format(source, &style).expect("formats")
}

#[test]
fn a_body_that_is_not_a_block_goes_on_its_own_line() {
    let source = "class A{void f(){if(a)b();else if(c)d();else e();while(x)y();for(;;);}}";
    assert_eq!(
        fmt(source),
        "class A {\n    void f() {\n        if (a)\n            b();\n        else if (c)\n            d();\n        else\n            e();\n        while (x)\n            y();\n        for (;;);\n    }\n}\n"
    );
}

#[test]
fn comments_stay_where_they_were() {
    let source = "class A { // trailing\n  /**\n     * Doc.\n     */\n  int x; /* after */\n\n\n\n\n  // alone\n  void f() { if (a) // why\n b(); }\n}";
    assert_eq!(
        fmt(source),
        "class A { // trailing\n    /**\n     * Doc.\n     */\n    int x; /* after */\n\n\n    // alone\n    void f() {\n        if (a) // why\n            b();\n    }\n}\n"
    );
}

#[test]
fn long_lists_and_chains_wrap_with_a_continuation_indent() {
    let style = JavaStyle {
        line_width: 40,
        ..JavaStyle::default()
    };
    let source = "class A{void f(){call(first, second, third, fourth);x = alpha + beta + gamma * delta + epsilon;}}";
    assert_eq!(
        fmt_with(source, style),
        "class A {\n    void f() {\n        call(first,\n                second,\n                third,\n                fourth);\n        x = alpha\n                + beta\n                + gamma * delta\n                + epsilon;\n    }\n}\n"
    );
}

#[test]
fn a_value_too_long_for_its_line_goes_on_the_next() {
    let style = JavaStyle {
        line_width: 40,
        ..JavaStyle::default()
    };
    let source = "class A{static final String NAME = compute(valueOfIt);}";
    assert_eq!(
        fmt_with(source, style),
        "class A {\n    static final String NAME =\n            compute(valueOfIt);\n}\n"
    );
}

#[test]
fn a_last_lambda_with_a_block_keeps_the_call_on_its_line() {
    let source = "class A{void f(){run(a, () -> {go();});}}";
    assert_eq!(
        fmt(source),
        "class A {\n    void f() {\n        run(a, () -> {\n            go();\n        });\n    }\n}\n"
    );
}

#[test]
fn switches_enums_and_annotations() {
    let source = "@Deprecated\nenum E { A, B,\n C; int v; }\nclass S { @Override public String toString() { switch (x) { case 1: case 2: return \"a\"; default: { return \"b\"; } } } int y = switch (x) { case 1 -> 2; default -> { yield 3; } }; }";
    assert_eq!(
        fmt(source),
        "@Deprecated\nenum E {\n    A, B,\n    C;\n    int v;\n}\nclass S {\n    @Override public String toString() {\n        switch (x) {\n            case 1:\n            case 2:\n                return \"a\";\n            default: {\n                return \"b\";\n            }\n        }\n    }\n    int y = switch (x) {\n        case 1 -> 2;\n        default -> {\n            yield 3;\n        }\n    };\n}\n"
    );
}

#[test]
fn a_long_declaration_header_wraps_before_its_clauses() {
    let style = JavaStyle {
        line_width: 50,
        ..JavaStyle::default()
    };
    let source = "public class Name extends Base implements First, Second {}";
    assert_eq!(
        fmt_with(source, style),
        "public class Name\n        extends Base\n        implements First, Second {}\n"
    );
}

#[test]
fn tabs_line_endings_and_text_blocks() {
    let style = JavaStyle {
        use_tabs: true,
        ..JavaStyle::default()
    };
    let source = "class A {\r\n  String s = \"\"\"\r\n      keep  \r\n        this\"\"\";\r\n}\r\n";
    assert_eq!(
        fmt_with(source, style),
        "class A {\r\n\tString s = \"\"\"\r\n      keep  \r\n        this\"\"\";\r\n}\r\n"
    );
}

#[test]
fn formatting_twice_changes_nothing_more() {
    let source = "package p;\n\n\nimport java.util.*;\n/** A. */\n@SuppressWarnings(\"x\")\npublic final class A<T extends Comparable<? super T>> implements Runnable {\n  private final Map<String,List<T>> m=new HashMap<>();\n  public void run(){ for(String k:m.keySet()){ m.get(k).forEach(v->System.out.println(k+\"=\"+v)); }\n  try(var in=open()){ in.read(); }catch(IOException|RuntimeException e){ throw new IllegalStateException(e); }finally{ done(); } }\n  record P(int x,int y){ P{ if(x<0) throw new IllegalArgumentException(); } }\n  int[][] grid={{1,2},{3,4}};\n  Object o=new Object(){ @Override public String toString(){ return \"o\"; } };\n}\n";
    let once = fmt(source);
    assert_eq!(fmt(&once), once);
    assert!(once.contains("for (String k : m.keySet()) {"), "{once}");
    assert!(
        once.contains("} catch (IOException | RuntimeException e) {"),
        "{once}"
    );
    assert!(once.contains("int[][] grid = {{1, 2}, {3, 4}};"), "{once}");
}

#[test]
fn long_chains_format_and_trees_too_deep_are_declined() {
    let chain = |n: usize| {
        format!(
            "class A {{ void f() {{ if (a) {{ }}{} x = 1{}; }} }}",
            " else if (b) { y(); }".repeat(n),
            " + 1".repeat(n)
        )
    };
    let started = std::time::Instant::now();
    let formatted = fmt(&chain(3000));
    assert!(formatted.contains("    } else if (b) {\n            y();\n        } else if (b) {"));
    assert!(
        started.elapsed().as_secs() < 10,
        "took {:?}",
        started.elapsed()
    );
    assert_eq!(
        format(&chain(20_000), &JavaStyle::default()),
        Err(Declined::TooDeep)
    );
}
