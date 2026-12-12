use devforge_java_syntax::kinds;
use devforge_syntax::{NodeOrToken, SyntaxNode};

use crate::parse;

/// Expression nodes, left out of shapes: their own tests look at them.
const EXPRESSIONS: [devforge_syntax::SyntaxKind; 23] = [
    kinds::LITERAL,
    kinds::NAME_EXPR,
    kinds::THIS_EXPR,
    kinds::SUPER_EXPR,
    kinds::PAREN_EXPR,
    kinds::FIELD_ACCESS,
    kinds::METHOD_CALL,
    kinds::CONSTRUCTOR_CALL,
    kinds::NEW_EXPR,
    kinds::ARRAY_CREATION,
    kinds::ARRAY_ACCESS,
    kinds::METHOD_REF,
    kinds::CLASS_LITERAL,
    kinds::LAMBDA_EXPR,
    kinds::CAST_EXPR,
    kinds::PREFIX_EXPR,
    kinds::POSTFIX_EXPR,
    kinds::BINARY_EXPR,
    kinds::INSTANCEOF_EXPR,
    kinds::CONDITIONAL_EXPR,
    kinds::ASSIGN_EXPR,
    kinds::SWITCH_EXPR,
    kinds::ARRAY_INIT,
];

/// The statements of `body`, inside a method, as nested kinds without tokens and trivia;
/// checks that the tree keeps every byte.
fn shape(body: &str) -> String {
    fn walk(node: &SyntaxNode, out: &mut String) {
        out.push_str(kinds::name(node.kind()).unwrap_or("ERROR"));
        let children: Vec<SyntaxNode> = node
            .children_with_tokens()
            .filter_map(NodeOrToken::into_node)
            .filter(|node| !EXPRESSIONS.contains(&node.kind()))
            .collect();
        if !children.is_empty() {
            out.push('(');
            for (index, child) in children.iter().enumerate() {
                if index > 0 {
                    out.push(' ');
                }
                walk(child, out);
            }
            out.push(')');
        }
    }
    let text = format!("void m() {{{body}}}");
    let parse = parse(&text);
    let root = parse.syntax();
    assert_eq!(root.text(), text);
    let block = root
        .descendants()
        .find(|node| node.kind() == kinds::BLOCK)
        .expect("block");
    let mut out = String::new();
    for (index, statement) in block.children().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        walk(&statement, &mut out);
    }
    out
}

fn errors(body: &str) -> Vec<String> {
    let text = format!("void m() {{{body}}}");
    parse(&text)
        .errors
        .iter()
        .map(|error| {
            let expected = error
                .expected
                .and_then(kinds::name)
                .map(|name| format!(" {name}"))
                .unwrap_or_default();
            // Offsets count from the start of the body.
            format!("{}@{}{expected}", error.code, error.offset.raw() - 10)
        })
        .collect()
}

#[test]
fn tells_declarations_from_expressions() {
    let body = "int a = 1, b[]; final var c = d; List<String> e; x.y.Z f = g; @A int h;\
                a = b; a < b; foo(x); a[i] = 1; x.y = z; i++; new A();";
    assert!(errors(body).is_empty(), "{:?}", errors(body));
    assert_eq!(
        shape(body),
        "LOCAL_VAR_DECL(PRIMITIVE_TYPE VARIABLE_DECLARATOR(NAME) VARIABLE_DECLARATOR(NAME DIM)) \
         LOCAL_VAR_DECL(MODIFIERS CLASS_TYPE(NAME) VARIABLE_DECLARATOR(NAME)) \
         LOCAL_VAR_DECL(CLASS_TYPE(NAME TYPE_ARGS(CLASS_TYPE(NAME))) VARIABLE_DECLARATOR(NAME)) \
         LOCAL_VAR_DECL(CLASS_TYPE(CLASS_TYPE(CLASS_TYPE(NAME) NAME) NAME) VARIABLE_DECLARATOR(NAME)) \
         LOCAL_VAR_DECL(MODIFIERS(ANNOTATION(QUALIFIED_NAME(NAME))) PRIMITIVE_TYPE VARIABLE_DECLARATOR(NAME)) \
         EXPR_STMT EXPR_STMT EXPR_STMT EXPR_STMT EXPR_STMT EXPR_STMT EXPR_STMT"
    );
}

#[test]
fn reads_control_flow() {
    let body = "if (a) b(); else { } while (c) ; do x++; while (d); \
                for (int i = 0, j; i < n; i++, j--) { } for (;;) break; for (a = 1; ; ) continue l; \
                for (final String s : list) {} l: return; return x ? y : z; throw e; \
                assert a : \"m\"; synchronized (this) {} yield = 1; yield 3;";
    assert!(errors(body).is_empty(), "{:?}", errors(body));
    assert_eq!(
        shape(body),
        "IF_STMT(EXPR_STMT BLOCK) WHILE_STMT(EMPTY_STMT) DO_STMT(EXPR_STMT) \
         FOR_STMT(LOCAL_VAR_DECL(PRIMITIVE_TYPE VARIABLE_DECLARATOR(NAME) VARIABLE_DECLARATOR(NAME)) FOR_UPDATE BLOCK) \
         FOR_STMT(BREAK_STMT) FOR_STMT(EXPR_LIST CONTINUE_STMT(NAME)) \
         FOR_EACH_STMT(MODIFIERS CLASS_TYPE(NAME) NAME BLOCK) LABELED_STMT(NAME RETURN_STMT) \
         RETURN_STMT THROW_STMT ASSERT_STMT SYNCHRONIZED_STMT(BLOCK) EXPR_STMT YIELD_STMT"
    );
}

#[test]
fn reads_try_and_switch() {
    let body = "try (var r = open(); other) { } catch (final A | B e) { } finally { } \
                try { } catch (E e) { } \
                switch (x) { case 1, 2: case 3: a(); b(); default: c(); } \
                switch (y) { case A -> f(); case B -> { } default -> throw e; } \
                switch (z) { }.run();";
    assert!(errors(body).is_empty(), "{:?}", errors(body));
    assert_eq!(
        shape(body),
        "TRY_STMT(RESOURCE_LIST(RESOURCE_DECL(CLASS_TYPE(NAME) NAME)) BLOCK \
         CATCH_CLAUSE(MODIFIERS CATCH_TYPE(CLASS_TYPE(NAME) CLASS_TYPE(NAME)) NAME BLOCK) FINALLY_CLAUSE(BLOCK)) \
         TRY_STMT(BLOCK CATCH_CLAUSE(CATCH_TYPE(CLASS_TYPE(NAME)) NAME BLOCK)) \
         SWITCH_STMT(SWITCH_BLOCK(SWITCH_GROUP(SWITCH_LABEL SWITCH_LABEL EXPR_STMT EXPR_STMT) SWITCH_GROUP(SWITCH_LABEL EXPR_STMT))) \
         SWITCH_STMT(SWITCH_BLOCK(SWITCH_RULE(SWITCH_LABEL) SWITCH_RULE(SWITCH_LABEL BLOCK) SWITCH_RULE(SWITCH_LABEL THROW_STMT))) \
         EXPR_STMT"
    );
}

#[test]
fn local_types_live_in_blocks() {
    assert_eq!(
        shape("class A { } final record R() { } @Ann interface I { } enum E { X }"),
        "CLASS_DECL(NAME CLASS_BODY) RECORD_DECL(MODIFIERS NAME RECORD_HEADER CLASS_BODY) \
         INTERFACE_DECL(MODIFIERS(ANNOTATION(QUALIFIED_NAME(NAME))) NAME CLASS_BODY) \
         ENUM_DECL(NAME ENUM_BODY(ENUM_CONSTANT(NAME)))"
    );
}

#[test]
fn recovers_inside_blocks() {
    let body = " if a) x(); ) ] while (b) else; static foo( ;";
    assert_eq!(
        errors(body),
        [
            "syntax.expected@3 L_PAREN",
            "java.parse.expected-statement@5",
            "syntax.expected@5 SEMICOLON",
            "java.parse.expected-statement@12",
            "java.parse.expected-statement@14",
            "java.parse.expected-statement@25",
            "java.parse.expected-statement@26",
            "java.parse.expected-statement@38",
            "syntax.expected@43 R_PAREN",
        ]
    );
    assert_eq!(
        shape(body),
        "IF_STMT(EXPR_STMT) ERROR EXPR_STMT ERROR ERROR WHILE_STMT ERROR EMPTY_STMT \
         ERROR(MODIFIERS) EXPR_STMT"
    );
}
