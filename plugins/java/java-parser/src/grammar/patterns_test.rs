use devforge_java_syntax::kinds;
use devforge_syntax::{NodeOrToken, SyntaxNode};

use crate::parse;

/// `node` as an s-expression: names, literals and plain types by their text, other nodes as
/// `(KIND parts...)`, trivia left out.
fn render(node: &SyntaxNode) -> String {
    let kind = node.kind();
    let plain_type = kind == kinds::CLASS_TYPE
        && node
            .descendants()
            .all(|node| [kinds::CLASS_TYPE, kinds::NAME].contains(&node.kind()));
    if [
        kinds::NAME_EXPR,
        kinds::LITERAL,
        kinds::NAME,
        kinds::PRIMITIVE_TYPE,
    ]
    .contains(&kind)
        || plain_type
    {
        return node.text().to_string().trim().to_string();
    }
    let mut parts = vec![kinds::name(kind).unwrap_or("ERROR").to_string()];
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(node) => parts.push(render(&node)),
            NodeOrToken::Token(token) if token.kind() != kinds::WHITESPACE => {
                parts.push(token.text().to_string());
            }
            NodeOrToken::Token(_) => {}
        }
    }
    format!("({})", parts.join(" "))
}

/// The value of `Object f = <text>;` as an s-expression; it must parse without problems.
fn value(text: &str) -> String {
    let source = format!("Object f = {text};");
    let parse = parse(&source);
    assert!(parse.errors.is_empty(), "{text}: {:?}", parse.errors);
    let root = parse.syntax();
    let declarator = root
        .descendants()
        .find(|node| node.kind() == kinds::VARIABLE_DECLARATOR)
        .expect("declarator");
    render(&declarator.children().nth(1).expect("value"))
}

/// The labels of the switch expression `text`, one string per label.
fn labels(text: &str) -> Vec<String> {
    let source = format!("Object f = {text};");
    let parse = parse(&source);
    assert!(parse.errors.is_empty(), "{text}: {:?}", parse.errors);
    parse
        .syntax()
        .descendants()
        .filter(|node| node.kind() == kinds::SWITCH_LABEL)
        .map(|node| render(&node))
        .collect()
}

#[test]
fn instanceof_takes_a_type_or_a_pattern() {
    assert_eq!(
        value("o instanceof String"),
        "(INSTANCEOF_EXPR o instanceof String)"
    );
    assert_eq!(
        value("o instanceof String s && s.isEmpty()"),
        "(BINARY_EXPR (INSTANCEOF_EXPR o instanceof (TYPE_PATTERN String s)) && \
         (METHOD_CALL s . isEmpty (ARGUMENTS ( ))))"
    );
    assert_eq!(
        value("o instanceof final List<?> l"),
        "(INSTANCEOF_EXPR o instanceof (TYPE_PATTERN (MODIFIERS final) \
         (CLASS_TYPE List (TYPE_ARGS < (WILDCARD_TYPE ?) >)) l))"
    );
    assert_eq!(
        value("o instanceof Point(int x, Line(var a, _))"),
        "(INSTANCEOF_EXPR o instanceof (RECORD_PATTERN Point ( (TYPE_PATTERN int x) , \
         (RECORD_PATTERN Line ( (TYPE_PATTERN var a) , (TYPE_PATTERN _) )) )))"
    );
}

#[test]
fn case_labels_take_patterns_constants_and_guards() {
    assert_eq!(
        labels(
            "switch (o) { case null, default -> 1; case String s when s.isEmpty() -> 2; \
             case Point(var x, _) -> 3; case Color.RED, A -> 4; case 1 + 2 -> 5; case a -> 6; \
             default -> 7; }"
        ),
        [
            "(SWITCH_LABEL case null , (DEFAULT_CASE_LABEL default))",
            "(SWITCH_LABEL case (TYPE_PATTERN String s) (GUARD when (METHOD_CALL s . isEmpty (ARGUMENTS ( )))))",
            "(SWITCH_LABEL case (RECORD_PATTERN Point ( (TYPE_PATTERN var x) , (TYPE_PATTERN _) )))",
            "(SWITCH_LABEL case (FIELD_ACCESS Color . RED) , A)",
            "(SWITCH_LABEL case (BINARY_EXPR 1 + 2))",
            "(SWITCH_LABEL case a)",
            "(SWITCH_LABEL default)",
        ]
    );
    // In groups too, and a rule may yield a lambda.
    assert_eq!(
        labels("switch (o) { case String s: case Integer i: yield 1; default: yield x -> 2; }"),
        [
            "(SWITCH_LABEL case (TYPE_PATTERN String s))",
            "(SWITCH_LABEL case (TYPE_PATTERN Integer i))",
            "(SWITCH_LABEL default)",
        ]
    );
}

#[test]
fn a_guard_in_parentheses_is_no_lambda() {
    assert_eq!(
        labels("switch (o) { case A a when (a.b() || c) -> { } default -> 1; }")[0],
        "(SWITCH_LABEL case (TYPE_PATTERN A a) (GUARD when (PAREN_EXPR ( (BINARY_EXPR \
         (METHOD_CALL a . b (ARGUMENTS ( ))) || c) ))))"
    );
}

#[test]
fn a_classic_for_may_hold_a_conditional() {
    let parse = parse(
        "void m() { for (int i = c ? 1 : 2, j; i < n; i++) { } \
                       for (List<? extends T> l : ls) { } }",
    );
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let kinds: Vec<_> = parse
        .syntax()
        .descendants()
        .filter(|node| [kinds::FOR_STMT, kinds::FOR_EACH_STMT].contains(&node.kind()))
        .map(|node| node.kind())
        .collect();
    assert_eq!(kinds, [kinds::FOR_STMT, kinds::FOR_EACH_STMT]);
}

#[test]
fn yield_with_a_call_stays_in_its_block() {
    let parse =
        parse("int m() { return switch (r) { case 1 -> { a(); yield f(x); } default -> 0; }; }");
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
}

#[test]
fn a_cast_constant_is_no_lambda() {
    assert_eq!(
        labels("switch (m) { case (int) A, (int) B -> 16; default -> 0; }")[0],
        "(SWITCH_LABEL case (CAST_EXPR ( int ) A) , (CAST_EXPR ( int ) B))"
    );
    let parse = parse("void m() { if (a) synchronized (b) { } yield(); }");
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
}

#[test]
fn a_variable_may_be_named_when() {
    assert_eq!(
        labels("switch (o) { case String when -> 1; }"),
        ["(SWITCH_LABEL case (TYPE_PATTERN String when))"]
    );
}
