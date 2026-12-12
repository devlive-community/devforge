use devforge_java_syntax::kinds;
use devforge_syntax::{NodeOrToken, SyntaxNode};

use crate::parse;

/// The declarations and statements of `text` as nested kinds, with the problems found;
/// expressions, names and types are left out, and the tree must keep every byte.
fn shape(text: &str) -> (String, Vec<String>) {
    fn shown(kind: devforge_syntax::SyntaxKind) -> bool {
        let name = kinds::name(kind).unwrap_or("ERROR");
        name == "ERROR"
            || name.ends_with("_DECL")
            || name.ends_with("_STMT")
            || name.ends_with("_BODY")
            || name == "BLOCK"
            || name == "FIELD_ACCESS"
    }
    fn walk(node: &SyntaxNode, out: &mut String) {
        let children: Vec<SyntaxNode> = node
            .children_with_tokens()
            .filter_map(NodeOrToken::into_node)
            .collect();
        let mut first = true;
        for child in children {
            if shown(child.kind()) {
                if !first {
                    out.push(' ');
                }
                first = false;
                out.push_str(kinds::name(child.kind()).unwrap_or("ERROR"));
                let mut inner = String::new();
                walk(&child, &mut inner);
                if !inner.is_empty() {
                    out.push('(');
                    out.push_str(&inner);
                    out.push(')');
                }
            } else {
                let mut inner = String::new();
                walk(&child, &mut inner);
                if !inner.is_empty() {
                    if !first {
                        out.push(' ');
                    }
                    first = false;
                    out.push_str(&inner);
                }
            }
        }
    }
    let parse = parse(text);
    let root = parse.syntax();
    assert_eq!(root.text(), text);
    let mut out = String::new();
    walk(&root, &mut out);
    let errors = parse
        .errors
        .iter()
        .map(|error| format!("{}@{}", error.code, error.offset.raw()))
        .collect();
    (out, errors)
}

#[test]
fn a_member_access_being_typed_keeps_its_place() {
    let (tree, errors) = shape("class A { void m() { foo. } }");
    assert_eq!(
        tree,
        "CLASS_DECL(CLASS_BODY(METHOD_DECL(BLOCK(EXPR_STMT(FIELD_ACCESS)))))"
    );
    assert_eq!(errors, ["syntax.expected@25", "syntax.expected@25"]);
}

#[test]
fn missing_semicolons_and_parentheses_cost_one_error_each() {
    let (tree, errors) = shape("class A { void m() { int a = 1\n f(a; if (b { } } }");
    assert_eq!(
        tree,
        "CLASS_DECL(CLASS_BODY(METHOD_DECL(BLOCK(LOCAL_VAR_DECL EXPR_STMT IF_STMT(BLOCK)))))"
    );
    assert_eq!(
        errors,
        [
            "syntax.expected@30",
            "syntax.expected@35",
            "syntax.expected@42"
        ]
    );
}

#[test]
fn an_unfinished_if_ends_with_its_block() {
    let (tree, errors) = shape("class A { void m() { if (a } void n() { } }");
    assert_eq!(
        tree,
        "CLASS_DECL(CLASS_BODY(METHOD_DECL(BLOCK(IF_STMT)) METHOD_DECL(BLOCK)))"
    );
    assert_eq!(
        errors,
        ["java.parse.expected-statement@26", "syntax.expected@26"]
    );
}

#[test]
fn an_unclosed_string_stays_on_its_line() {
    let (tree, errors) = shape("class A {\n  String s = \"abc;\n  int b;\n}");
    assert_eq!(tree, "CLASS_DECL(CLASS_BODY(FIELD_DECL FIELD_DECL))");
    assert_eq!(errors.len(), 2, "{errors:?}");
}

#[test]
fn a_brace_too_many_keeps_the_members_after_it() {
    let text = "class A {\n  void m() { if (x) { } } }\n  void n() { }\n}\nclass B { }";
    let (tree, errors) = shape(text);
    assert_eq!(
        tree,
        "CLASS_DECL(CLASS_BODY(METHOD_DECL(BLOCK(IF_STMT(BLOCK))) ERROR METHOD_DECL(BLOCK))) \
         CLASS_DECL(CLASS_BODY)"
    );
    assert_eq!(errors, ["java.parse.unexpected-close@36"]);
    // Where nothing like a member follows, the brace closes the class.
    let (tree, _) = shape("class A { } }");
    assert_eq!(tree, "CLASS_DECL(CLASS_BODY) ERROR");
}

#[test]
fn a_block_left_open_gives_back_the_members_after_it() {
    let text = "class A {\n  void m() { int x;\n  private int y;\n  void n() { }\n}";
    let (tree, errors) = shape(text);
    assert_eq!(
        tree,
        "CLASS_DECL(CLASS_BODY(METHOD_DECL(BLOCK(LOCAL_VAR_DECL)) FIELD_DECL METHOD_DECL(BLOCK)))"
    );
    assert_eq!(errors, ["syntax.expected@29"]);
}

#[test]
fn statements_outside_methods_stay_whole() {
    let text = "class A {\n  x = 1;\n  foo.bar();\n  if (a) { }\n  A() { }\n  int y;\n}\nfoo();";
    let (tree, errors) = shape(text);
    assert_eq!(
        tree,
        "CLASS_DECL(CLASS_BODY(ERROR(EXPR_STMT) ERROR(EXPR_STMT) ERROR(IF_STMT(BLOCK)) \
         CONSTRUCTOR_DECL(BLOCK) FIELD_DECL)) ERROR(EXPR_STMT)"
    );
    assert_eq!(
        errors,
        [
            "java.parse.statement-outside-method@12",
            "java.parse.statement-outside-method@21",
            "java.parse.statement-outside-method@34",
            "java.parse.statement-outside-method@66",
        ]
    );
}
