use devforge_java_syntax::kinds;
use devforge_syntax::{NodeOrToken, SyntaxNode};

use crate::parse;

/// The tree of `node` as an s-expression: leaves that are just a name, a literal or a plain
/// type by their text, every other node as `(KIND parts...)`, trivia left out.
fn render(node: &SyntaxNode) -> String {
    let kind = node.kind();
    let simple = [
        kinds::NAME_EXPR,
        kinds::LITERAL,
        kinds::NAME,
        kinds::PRIMITIVE_TYPE,
    ];
    let plain_type = kind == kinds::CLASS_TYPE
        && node
            .descendants()
            .all(|node| [kinds::CLASS_TYPE, kinds::NAME].contains(&node.kind()));
    if simple.contains(&kind) || plain_type {
        return node.text().to_string().trim().to_string();
    }
    let mut parts = vec![kinds::name(kind).unwrap_or("ERROR").to_string()];
    for child in node.children_with_tokens() {
        match child {
            NodeOrToken::Node(node) => parts.push(render(&node)),
            NodeOrToken::Token(token) => {
                if ![kinds::WHITESPACE, kinds::LINE_COMMENT, kinds::BLOCK_COMMENT]
                    .contains(&token.kind())
                {
                    parts.push(token.text().to_string());
                }
            }
        }
    }
    format!("({})", parts.join(" "))
}

/// The expression `text` as an s-expression, with the problems found in it.
fn expr(text: &str) -> (String, Vec<String>) {
    let source = format!("Object f = {text};");
    let parse = parse(&source);
    let root = parse.syntax();
    assert_eq!(root.text(), source);
    let declarator = root
        .descendants()
        .find(|node| node.kind() == kinds::VARIABLE_DECLARATOR)
        .expect("declarator");
    let value = declarator.children().nth(1).expect("value");
    let errors = parse
        .errors
        .iter()
        .map(|error| format!("{}@{}", error.code, error.offset.raw() - 11))
        .collect();
    (render(&value), errors)
}

/// The expression `text` as an s-expression; it must parse without problems.
fn ok(text: &str) -> String {
    let (tree, errors) = expr(text);
    assert!(errors.is_empty(), "{text}: {errors:?}\n{tree}");
    tree
}

#[test]
fn binds_by_precedence_and_associativity() {
    assert_eq!(
        ok("a + b * c - d"),
        "(BINARY_EXPR (BINARY_EXPR a + (BINARY_EXPR b * c)) - d)"
    );
    assert_eq!(ok("a = b += c"), "(ASSIGN_EXPR a = (ASSIGN_EXPR b += c))");
    assert_eq!(
        ok("a || b && c | d ^ e & f == g < h << i"),
        "(BINARY_EXPR a || (BINARY_EXPR b && (BINARY_EXPR c | (BINARY_EXPR d ^ (BINARY_EXPR e & \
         (BINARY_EXPR f == (BINARY_EXPR g < (BINARY_EXPR h << i))))))))"
    );
    assert_eq!(
        ok("a ? b : c ? d : e"),
        "(CONDITIONAL_EXPR a ? b : (CONDITIONAL_EXPR c ? d : e))"
    );
    assert_eq!(
        ok("x = a ? b = 1 : c"),
        "(ASSIGN_EXPR x = (CONDITIONAL_EXPR a ? (ASSIGN_EXPR b = 1) : c))"
    );
    assert_eq!(
        ok("-a++ + !b"),
        "(BINARY_EXPR (PREFIX_EXPR - (POSTFIX_EXPR a ++)) + (PREFIX_EXPR ! b))"
    );
    assert_eq!(
        ok("a instanceof String && b"),
        "(BINARY_EXPR (INSTANCEOF_EXPR a instanceof String) && b)"
    );
}

#[test]
fn joins_the_closing_angles_of_shifts() {
    assert_eq!(
        ok("a >> b >>> c"),
        "(BINARY_EXPR (BINARY_EXPR a >> b) >>> c)"
    );
    assert_eq!(ok("a >= b"), "(BINARY_EXPR a >= b)");
    assert_eq!(ok("a >>= b"), "(ASSIGN_EXPR a >>= b)");
    assert_eq!(ok("a >>>= b"), "(ASSIGN_EXPR a >>>= b)");
    // Apart, they are two operators, and an operand is missing.
    let (tree, errors) = expr("a > > b");
    assert_eq!(tree, "(BINARY_EXPR (BINARY_EXPR a >) > b)");
    assert_eq!(errors, ["java.parse.expected-expression@3"]);
}

#[test]
fn reads_primaries_and_postfixes() {
    assert_eq!(
        ok("a.b.c(1, \"s\")[i].d"),
        "(FIELD_ACCESS (ARRAY_ACCESS (METHOD_CALL (FIELD_ACCESS a . b) . c (ARGUMENTS ( 1 , \"s\" ))) [ i ]) . d)"
    );
    assert_eq!(
        ok("this.<T>m()"),
        "(METHOD_CALL (THIS_EXPR this) . (TYPE_ARGS < T >) m (ARGUMENTS ( )))"
    );
    assert_eq!(
        ok("Outer.this.x"),
        "(FIELD_ACCESS (THIS_EXPR Outer . this) . x)"
    );
    assert_eq!(
        ok("super.m()"),
        "(METHOD_CALL (SUPER_EXPR super) . m (ARGUMENTS ( )))"
    );
    assert_eq!(
        ok("(a + b) * c"),
        "(BINARY_EXPR (PAREN_EXPR ( (BINARY_EXPR a + b) )) * c)"
    );
    assert_eq!(ok("int.class"), "(CLASS_LITERAL int . class)");
    assert_eq!(
        ok("java.lang.String[].class"),
        "(CLASS_LITERAL (ARRAY_TYPE java.lang.String (DIM [ ])) . class)"
    );
    assert_eq!(
        ok("switch (x) { default -> 1; }").split(' ').next(),
        Some("(SWITCH_EXPR")
    );
}

#[test]
fn reads_creations() {
    assert_eq!(
        ok("new java.util.ArrayList<>(n) { }"),
        "(NEW_EXPR new (CLASS_TYPE java.util . ArrayList (TYPE_ARGS < >)) (ARGUMENTS ( n )) (CLASS_BODY { }))"
    );
    assert_eq!(
        ok("new int[n][]"),
        "(ARRAY_CREATION new int (DIM_EXPR [ n ]) (DIM [ ]))"
    );
    assert_eq!(
        ok("new String[] {\"a\", }"),
        "(ARRAY_CREATION new String (DIM [ ]) (ARRAY_INIT { \"a\" , }))"
    );
    assert_eq!(
        ok("outer.new Inner()"),
        "(NEW_EXPR outer . new Inner (ARGUMENTS ( )))"
    );
    assert_eq!(ok("{1, {2}}"), "(ARRAY_INIT { 1 , (ARRAY_INIT { 2 }) })");
}

#[test]
fn tells_casts_from_parentheses() {
    assert_eq!(ok("(int) -x"), "(CAST_EXPR ( int ) (PREFIX_EXPR - x))");
    assert_eq!(ok("(a) - x"), "(BINARY_EXPR (PAREN_EXPR ( a )) - x)");
    assert_eq!(
        ok("(List<T>) x.y"),
        "(CAST_EXPR ( (CLASS_TYPE List (TYPE_ARGS < T >)) ) (FIELD_ACCESS x . y))"
    );
    assert_eq!(
        ok("(A & B) () -> {}")
            .split(' ')
            .take(3)
            .collect::<Vec<_>>(),
        ["(CAST_EXPR", "(", "A"]
    );
    assert_eq!(ok("(a < b)"), "(PAREN_EXPR ( (BINARY_EXPR a < b) ))");
    assert_eq!(
        ok("(String) (Object) s"),
        "(CAST_EXPR ( String ) (CAST_EXPR ( Object ) s))"
    );
}

#[test]
fn reads_lambdas_and_method_references() {
    assert_eq!(
        ok("x -> x + 1"),
        "(LAMBDA_EXPR (LAMBDA_PARAMS x) -> (BINARY_EXPR x + 1))"
    );
    assert_eq!(
        ok("(a, b) -> { }"),
        "(LAMBDA_EXPR (LAMBDA_PARAMS ( (LAMBDA_PARAM a) , (LAMBDA_PARAM b) )) -> (BLOCK { }))"
    );
    assert_eq!(
        ok("(final int a, String... b) -> a"),
        "(LAMBDA_EXPR (LAMBDA_PARAMS ( (LAMBDA_PARAM (MODIFIERS final) int a) , (LAMBDA_PARAM String ... b) )) -> a)"
    );
    assert_eq!(
        ok("() -> () -> 1")
            .split(' ')
            .filter(|part| *part == "(LAMBDA_EXPR")
            .count(),
        2
    );
    assert_eq!(
        ok("System.out::println"),
        "(METHOD_REF (FIELD_ACCESS System . out) :: println)"
    );
    assert_eq!(
        ok("List<String>::new"),
        "(METHOD_REF (CLASS_TYPE List (TYPE_ARGS < String >)) :: new)"
    );
    assert_eq!(
        ok("int[]::clone"),
        "(METHOD_REF (ARRAY_TYPE int (DIM [ ])) :: clone)"
    );
    assert_eq!(
        ok("super::<T>m"),
        "(METHOD_REF (SUPER_EXPR super) :: (TYPE_ARGS < T >) m)"
    );
}

#[test]
fn reads_annotation_values_and_constructor_calls() {
    let parse = parse(
        "@A(x = {1, @B}, y = \"s\" + 1) @C(D.class) class E { E() { this(1); } \
         F() { outer.super(); } @interface G { int[] v() default {1}; } }",
    );
    assert!(parse.errors.is_empty(), "{:?}", parse.errors);
    let tree = render(&parse.syntax());
    for part in [
        "(ANNOTATION_ARG x = (ELEMENT_ARRAY { 1 , (ANNOTATION @ (QUALIFIED_NAME B)) }))",
        "(ANNOTATION_ARG y = (BINARY_EXPR \"s\" + 1))",
        "(ANNOTATION_ARG (CLASS_LITERAL D . class))",
        "(EXPR_STMT (CONSTRUCTOR_CALL this (ARGUMENTS ( 1 ))) ;)",
        "(EXPR_STMT (CONSTRUCTOR_CALL outer . super (ARGUMENTS ( ))) ;)",
        "(DEFAULT_VALUE default (ELEMENT_ARRAY { 1 }))",
    ] {
        assert!(tree.contains(part), "missing {part}\n{tree}");
    }
}

#[test]
fn recovers_inside_expressions() {
    let (tree, errors) = expr("f(a, , b) + (c");
    assert_eq!(
        errors,
        ["java.parse.expected-expression@4", "syntax.expected@14"]
    );
    assert!(
        tree.starts_with("(BINARY_EXPR (METHOD_CALL f (ARGUMENTS ( a ,"),
        "{tree}"
    );
    let (_, errors) = expr("a +");
    assert_eq!(errors, ["java.parse.expected-expression@3"]);
}
