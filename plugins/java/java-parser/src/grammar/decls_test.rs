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

/// The declarations of `text` as nested kinds, tokens and trivia left out; checks that the
/// tree keeps every byte.
fn shape(text: &str) -> String {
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
    let parse = parse(text);
    let root = parse.syntax();
    assert_eq!(root.text(), text);
    let mut out = String::new();
    walk(&root, &mut out);
    out
}

fn errors(text: &str) -> Vec<String> {
    parse(text)
        .errors
        .iter()
        .map(|error| {
            let expected = error
                .expected
                .and_then(kinds::name)
                .map(|name| format!(" {name}"))
                .unwrap_or_default();
            format!("{}@{}{expected}", error.code, error.offset.raw())
        })
        .collect()
}

#[test]
fn reads_a_class_and_its_members() {
    let text = "public abstract class A<T extends Comparable<T> & Serializable> extends B \
                implements C, D<String> {\n\
                  private static final int X = 1, y[] = {1, 2};\n\
                  A(int a) throws E {}\n\
                  public <U> java.util.List<? extends U>[] m(final U... rest) { return null; }\n\
                  abstract void n(@Ann A this);\n\
                  static { }\n\
                  { }\n\
                  ;\n\
                  class Inner {}\n\
                }";
    assert!(errors(text).is_empty(), "{:?}", errors(text));
    assert_eq!(
        shape(text),
        "SOURCE_FILE(CLASS_DECL(\
         MODIFIERS NAME \
         TYPE_PARAMS(TYPE_PARAM(NAME TYPE_BOUND(CLASS_TYPE(NAME TYPE_ARGS(CLASS_TYPE(NAME))) CLASS_TYPE(NAME)))) \
         EXTENDS_CLAUSE(CLASS_TYPE(NAME)) \
         IMPLEMENTS_CLAUSE(CLASS_TYPE(NAME) CLASS_TYPE(NAME TYPE_ARGS(CLASS_TYPE(NAME)))) \
         CLASS_BODY(\
         FIELD_DECL(MODIFIERS PRIMITIVE_TYPE VARIABLE_DECLARATOR(NAME) VARIABLE_DECLARATOR(NAME DIM)) \
         CONSTRUCTOR_DECL(NAME PARAM_LIST(PARAM(PRIMITIVE_TYPE NAME)) THROWS_CLAUSE(CLASS_TYPE(NAME)) BLOCK) \
         METHOD_DECL(MODIFIERS TYPE_PARAMS(TYPE_PARAM(NAME)) \
         ARRAY_TYPE(CLASS_TYPE(CLASS_TYPE(CLASS_TYPE(NAME) NAME) NAME TYPE_ARGS(WILDCARD_TYPE(WILDCARD_BOUND(CLASS_TYPE(NAME))))) DIM) \
         NAME PARAM_LIST(PARAM(MODIFIERS CLASS_TYPE(NAME) NAME)) BLOCK(RETURN_STMT)) \
         METHOD_DECL(MODIFIERS PRIMITIVE_TYPE NAME PARAM_LIST(RECEIVER_PARAM(MODIFIERS(ANNOTATION(QUALIFIED_NAME(NAME))) CLASS_TYPE(NAME)))) \
         INITIALIZER_BLOCK(BLOCK) INITIALIZER_BLOCK(BLOCK) EMPTY_DECL \
         CLASS_DECL(NAME CLASS_BODY))))"
    );
}

#[test]
fn reads_interfaces_enums_records_and_annotation_types() {
    let text = "sealed interface S permits A, B { default void m() {} }\n\
                non-sealed class A implements S {}\n\
                enum E implements S { X, Y(1) { void m() {} }, ; int v; }\n\
                record R<T>(int a, T... b) implements S { R { } static int c; }\n\
                @interface Ann { int v() default 1; String[] w(); }";
    assert!(errors(text).is_empty(), "{:?}", errors(text));
    let shape = shape(text);
    for part in [
        "INTERFACE_DECL(MODIFIERS NAME PERMITS_CLAUSE(CLASS_TYPE(NAME) CLASS_TYPE(NAME)) CLASS_BODY(METHOD_DECL(MODIFIERS PRIMITIVE_TYPE NAME PARAM_LIST BLOCK)))",
        "CLASS_DECL(MODIFIERS NAME IMPLEMENTS_CLAUSE(CLASS_TYPE(NAME)) CLASS_BODY)",
        "ENUM_BODY(ENUM_CONSTANT(NAME) ENUM_CONSTANT(NAME ARGUMENTS CLASS_BODY(METHOD_DECL(PRIMITIVE_TYPE NAME PARAM_LIST BLOCK))) FIELD_DECL(PRIMITIVE_TYPE VARIABLE_DECLARATOR(NAME)))",
        "RECORD_DECL(NAME TYPE_PARAMS(TYPE_PARAM(NAME)) RECORD_HEADER(RECORD_COMPONENT(PRIMITIVE_TYPE NAME) RECORD_COMPONENT(CLASS_TYPE(NAME) NAME))",
        "COMPACT_CONSTRUCTOR_DECL(NAME BLOCK)",
        "ANNOTATION_TYPE_DECL(NAME CLASS_BODY(METHOD_DECL(PRIMITIVE_TYPE NAME PARAM_LIST DEFAULT_VALUE) METHOD_DECL(ARRAY_TYPE(CLASS_TYPE(NAME) DIM) NAME PARAM_LIST)))",
    ] {
        assert!(shape.contains(part), "missing {part}\n{shape}");
    }
    let tree = parse(text).syntax().debug_tree();
    let names: Vec<_> = parse(text)
        .syntax()
        .descendants_with_tokens()
        .filter_map(NodeOrToken::into_token)
        .filter(|token| {
            [
                kinds::SEALED_KW,
                kinds::NON_SEALED_KW,
                kinds::PERMITS_KW,
                kinds::RECORD_KW,
            ]
            .contains(&token.kind())
        })
        .map(|token| token.text().to_string())
        .collect();
    assert_eq!(
        names,
        ["sealed", "permits", "non-sealed", "record"],
        "{tree}"
    );
}

#[test]
fn a_file_may_hold_methods_and_fields() {
    assert_eq!(
        shape("void main() { }\nint count;"),
        "SOURCE_FILE(METHOD_DECL(PRIMITIVE_TYPE NAME PARAM_LIST BLOCK) FIELD_DECL(PRIMITIVE_TYPE VARIABLE_DECLARATOR(NAME)))"
    );
    // Names that are keywords only in places stay names elsewhere.
    assert_eq!(
        shape("record record; sealed x;"),
        "SOURCE_FILE(FIELD_DECL(CLASS_TYPE(NAME) VARIABLE_DECLARATOR(NAME)) FIELD_DECL(CLASS_TYPE(NAME) VARIABLE_DECLARATOR(NAME)))"
    );
}

#[test]
fn recovers_inside_class_bodies() {
    let text = "class A {\n  int x\n  + - ;\n  public\n  void m(int a b, ) {}\n}\nclass B {}";
    assert_eq!(
        errors(text),
        [
            "syntax.expected@17 SEMICOLON",
            "java.parse.expected-member@20",
            "java.parse.expected-member@22",
            // `b` is a second parameter, missing its name.
            "syntax.expected@51 IDENT",
        ]
    );
    let shape = shape(text);
    assert!(shape.ends_with("CLASS_DECL(NAME CLASS_BODY))"), "{shape}");
    assert!(
        shape.contains("METHOD_DECL(MODIFIERS PRIMITIVE_TYPE NAME PARAM_LIST(PARAM(PRIMITIVE_TYPE NAME) PARAM(CLASS_TYPE(NAME))) BLOCK)"),
        "{shape}"
    );
}

#[test]
fn annotations_on_dimensions_and_varargs_are_part_of_the_type() {
    let text = "class A {\n\
      transient int @Nullable [] entries;\n\
      String @A [] @B [] grid @C [];\n\
      static int hash(@Nullable Object @Nullable ... objects) { return 0; }\n\
      record R(int @A ... xs) {}\n\
    }";
    assert!(errors(text).is_empty(), "{:?}", errors(text));
    assert_eq!(
        shape(text),
        "SOURCE_FILE(CLASS_DECL(NAME CLASS_BODY(\
         FIELD_DECL(MODIFIERS ARRAY_TYPE(PRIMITIVE_TYPE DIM(ANNOTATION(QUALIFIED_NAME(NAME)))) VARIABLE_DECLARATOR(NAME)) \
         FIELD_DECL(ARRAY_TYPE(ARRAY_TYPE(CLASS_TYPE(NAME) DIM(ANNOTATION(QUALIFIED_NAME(NAME)))) DIM(ANNOTATION(QUALIFIED_NAME(NAME)))) \
         VARIABLE_DECLARATOR(NAME DIM(ANNOTATION(QUALIFIED_NAME(NAME))))) \
         METHOD_DECL(MODIFIERS PRIMITIVE_TYPE NAME PARAM_LIST(PARAM(MODIFIERS(ANNOTATION(QUALIFIED_NAME(NAME))) CLASS_TYPE(NAME) \
         ANNOTATION(QUALIFIED_NAME(NAME)) NAME)) BLOCK(RETURN_STMT)) \
         RECORD_DECL(NAME RECORD_HEADER(RECORD_COMPONENT(PRIMITIVE_TYPE ANNOTATION(QUALIFIED_NAME(NAME)) NAME)) CLASS_BODY))))"
    );
}

#[test]
fn annotated_dimensions_parse_in_bodies_too() {
    let text = "class A { void m() {\n\
      int @A [] xs = new int[3] @B [];\n\
      java.util.function.Consumer<String[]> f = (String @C ... rest) -> {};\n\
      for (String @D [] row : grid) {}\n\
    } }";
    assert!(errors(text).is_empty(), "{:?}", errors(text));
    let root = parse(text).syntax();
    let local = root
        .descendants()
        .find(|n| n.kind() == kinds::LOCAL_VAR_DECL)
        .expect("a local declaration");
    assert!(local.text().to_string().starts_with("int @A [] xs"));
}
