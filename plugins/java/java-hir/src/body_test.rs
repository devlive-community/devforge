use devforge_java_stubs::{ClassRef, Primitive, TypeRef};
use devforge_java_syntax::kinds::*;
use devforge_syntax::SyntaxNode;

use super::{
    ArmBody, Body, BodyRoot, BodySourceMap, Expr, Label, LambdaBody, LiteralKind, Pat, Stmt,
    StmtId, TryResource,
};

/// The body of the first declaration of `kind` named `name` in `text`, with the tree.
fn lower(
    text: &str,
    kind: devforge_syntax::SyntaxKind,
    name: &str,
) -> (Body, BodySourceMap, SyntaxNode) {
    let root = devforge_java_parser::parse(text).syntax();
    let owner = root
        .descendants()
        .find(|node| {
            node.kind() == kind
                && node
                    .children()
                    .find(|c| c.kind() == NAME)
                    .is_some_and(|n| n.text().to_string().trim() == name)
        })
        .expect("owner");
    let (body, map) = Body::lower(&owner);
    (body, map, root)
}

fn block(body: &Body) -> Vec<StmtId> {
    match body.root {
        Some(BodyRoot::Block(root)) => match &body[root] {
            Stmt::Block(stmts) => stmts.clone(),
            other => panic!("not a block: {other:?}"),
        },
        ref other => panic!("no block: {other:?}"),
    }
}

fn class(name: &str) -> TypeRef {
    TypeRef::Class(ClassRef::named(name))
}

#[test]
fn statements_and_expressions_lower_with_their_parts() {
    let text = "class A {\n\
      int m(int n, String... rest) {\n\
        var list = new java.util.ArrayList<String>();\n\
        int i = 0, xs[] = {1, 2};\n\
        for (String s : rest) { list.add(s); }\n\
        if ((n + 1) > 2) return n; else i++;\n\
        return list.size() > 0 ? 1 : 0;\n\
      }\n\
    }";
    let (body, map, root) = lower(text, METHOD_DECL, "m");
    let params: Vec<&Pat> = body.params.iter().map(|&p| &body[p]).collect();
    assert_eq!(
        params,
        [
            &Pat::Bind {
                name: Some("n".into()),
                ty: Some(TypeRef::Primitive(Primitive::Int)),
                is_final: false
            },
            &Pat::Bind {
                name: Some("rest".into()),
                ty: Some(TypeRef::Array(Box::new(class("String")))),
                is_final: false
            },
        ]
    );
    let stmts = block(&body);
    assert_eq!(stmts.len(), 5);
    let Stmt::Local(vars) = &body[stmts[0]] else {
        panic!("a local")
    };
    assert!(
        matches!(&body[vars[0].0], Pat::Bind { ty: None, .. }),
        "var leaves the type to infer"
    );
    assert!(matches!(
        &body[vars[0].1.expect("init")],
        Expr::New {
            anonymous: false,
            ..
        }
    ));
    let Stmt::Local(two) = &body[stmts[1]] else {
        panic!("a local")
    };
    assert_eq!(two.len(), 2, "one declaration of two variables");
    assert!(matches!(
        &body[two[1].0],
        Pat::Bind {
            ty: Some(TypeRef::Array(_)),
            ..
        }
    ));
    assert!(matches!(&body[two[1].1.expect("init")], Expr::ArrayInit(items) if items.len() == 2));
    assert!(matches!(&body[stmts[2]], Stmt::ForEach { .. }));
    let Stmt::If {
        condition,
        otherwise,
        ..
    } = &body[stmts[3]]
    else {
        panic!("an if")
    };
    let Expr::Binary { op, lhs, .. } = &body[*condition] else {
        panic!("a comparison")
    };
    assert_eq!(op, ">");
    assert!(
        matches!(&body[*lhs], Expr::Binary { op, .. } if op == "+"),
        "parentheses are dropped"
    );
    assert!(otherwise.is_some());
    // The source map leads back to the syntax, parentheses included.
    let paren = root
        .descendants()
        .find(|node| node.kind() == PAREN_EXPR)
        .expect("parens");
    assert_eq!(map.expr_of(&paren), Some(*lhs));
    let (kind, _) = map.expr_syntax(*condition).expect("syntax");
    assert_eq!(kind, BINARY_EXPR);
}

#[test]
fn lambdas_switches_patterns_and_try_lower() {
    let text = "class A {\n\
      Object m(Object o) throws Exception {\n\
        java.util.function.Function<String, Integer> f = s -> s.length();\n\
        Runnable r = () -> { System.out.println(\"hi\"); };\n\
        if (o instanceof String s && !s.isEmpty()) return s;\n\
        try (var in = open(); out) { } catch (IllegalStateException | IllegalArgumentException e) { throw e; } finally { }\n\
        int k = switch (o) {\n\
          case Integer i when i > 0 -> i;\n\
          case null, default -> { yield 0; }\n\
        };\n\
        switch (k) { case 1: case 2: k++; break; default: k--; }\n\
        return String::valueOf;\n\
      }\n\
    }";
    let (body, _, _) = lower(text, METHOD_DECL, "m");
    let stmts = block(&body);
    let Stmt::Local(f) = &body[stmts[0]] else {
        panic!("local")
    };
    let Expr::Lambda {
        params,
        body: LambdaBody::Expr(call),
    } = &body[f[0].1.expect("lambda")]
    else {
        panic!("an expression lambda")
    };
    assert!(matches!(&body[params[0]], Pat::Bind { ty: None, .. }));
    assert!(matches!(&body[*call], Expr::Call { name, .. } if name == "length"));
    let Stmt::Local(r) = &body[stmts[1]] else {
        panic!("local")
    };
    assert!(matches!(
        &body[r[0].1.expect("lambda")],
        Expr::Lambda {
            body: LambdaBody::Block(_),
            ..
        }
    ));

    let Stmt::If { condition, .. } = &body[stmts[2]] else {
        panic!("if")
    };
    let Expr::Binary { lhs, .. } = &body[*condition] else {
        panic!("&&")
    };
    let Expr::InstanceOf { pattern, .. } = &body[*lhs] else {
        panic!("instanceof")
    };
    assert_eq!(
        body[*pattern],
        Pat::Bind {
            name: Some("s".into()),
            ty: Some(class("String")),
            is_final: false
        }
    );

    let Stmt::Try {
        resources,
        catches,
        finally,
        ..
    } = &body[stmts[3]]
    else {
        panic!("try")
    };
    assert!(matches!(resources[0], TryResource::Decl(..)));
    assert!(matches!(resources[1], TryResource::Expr(_)));
    assert_eq!(catches[0].types.len(), 2, "a union of two");
    assert!(matches!(
        &body[catches[0].variable],
        Pat::Bind { ty: None, .. }
    ));
    assert!(finally.is_some());

    let Stmt::Local(k) = &body[stmts[4]] else {
        panic!("local")
    };
    let Expr::Switch { arms, .. } = &body[k[0].1.expect("switch")] else {
        panic!("switch expression")
    };
    assert_eq!(arms.len(), 2);
    assert!(matches!(arms[0].labels[0], Label::Pattern(_)));
    assert!(arms[0].guard.is_some());
    assert!(matches!(arms[0].body, ArmBody::Expr(_)));
    assert!(matches!(
        &arms[1].labels[..],
        [Label::Expr(_), Label::Default]
    ));
    assert!(matches!(arms[1].body, ArmBody::Stmt(_)));

    let Stmt::Switch { arms, .. } = &body[stmts[5]] else {
        panic!("switch statement")
    };
    assert_eq!(arms.len(), 2);
    assert_eq!(arms[0].labels.len(), 2, "case 1: case 2: is one group");
    assert!(matches!(&arms[0].body, ArmBody::Stmts(s) if s.len() == 2));

    let Stmt::Return(Some(reference)) = &body[stmts[6]] else {
        panic!("return")
    };
    assert!(matches!(&body[*reference], Expr::MethodRef { name, .. } if name == "valueOf"));
}

#[test]
fn fields_initializers_and_broken_bodies_lower() {
    let text = "class A {\n\
      int x = 1 + 2;\n\
      static { counter = 0; class Local {} }\n\
      void broken() { if (a. ) foo(; int }\n\
    }";
    let (field, _, _) = lower(text, VARIABLE_DECLARATOR, "x");
    let Some(BodyRoot::Expr(root)) = field.root else {
        panic!("an expression")
    };
    assert!(matches!(&field[root], Expr::Binary { .. }));
    let literal = field
        .exprs()
        .find_map(|(_, e)| match e {
            Expr::Literal { kind, text } => Some((*kind, text.clone())),
            _ => None,
        })
        .expect("literal");
    assert_eq!(literal, (LiteralKind::Int, "1".to_string()));

    let root = devforge_java_parser::parse(text).syntax();
    let initializer = root
        .descendants()
        .find(|n| n.kind() == INITIALIZER_BLOCK)
        .expect("initializer");
    let (init, _) = Body::lower(&initializer);
    assert!(
        init.stmts()
            .any(|(_, s)| matches!(s, Stmt::LocalClass { name, .. } if name == "Local"))
    );

    let (broken, _, _) = lower(text, METHOD_DECL, "broken");
    assert!(!block(&broken).is_empty(), "a broken body still lowers");
}

#[test]
fn equal_code_lowers_to_equal_bodies() {
    let a = lower("class A { void m() { int x = 1; } }", METHOD_DECL, "m").0;
    let b = lower(
        "class A {\n\n  void m() {\n    int x = 1;\n  }\n}",
        METHOD_DECL,
        "m",
    )
    .0;
    assert_eq!(a, b, "where the code is does not matter");
}

#[test]
fn a_for_loops_body_is_not_its_initializer() {
    let (body, _, _) = lower(
        "class A { void m() { for (int i = 0; i < 3; i++) { i--; } } }",
        METHOD_DECL,
        "m",
    );
    let stmts = block(&body);
    let Stmt::For {
        init,
        body: loop_body,
        ..
    } = &body[stmts[0]]
    else {
        panic!("a for")
    };
    assert!(matches!(body[init[0]], Stmt::Local(_)));
    assert!(matches!(&body[*loop_body], Stmt::Block(inner) if inner.len() == 1));
}

#[test]
fn untyped_lambda_parameters_in_parentheses_have_no_type() {
    let text = "class A { void m() { java.util.function.BiFunction<String, Integer, String> f = (a, b) -> a; java.util.function.BiFunction<String, Integer, String> g = (String a, var b) -> a; } }";
    let (body, _, _) = lower(text, METHOD_DECL, "m");
    let params = |stmt: StmtId| {
        let Stmt::Local(local) = &body[stmt] else {
            panic!("local")
        };
        let Expr::Lambda { params, .. } = &body[local[0].1.expect("lambda")] else {
            panic!("lambda")
        };
        params
            .iter()
            .map(|&p| match &body[p] {
                Pat::Bind { ty, .. } => ty.clone(),
                other => panic!("{other:?}"),
            })
            .collect::<Vec<_>>()
    };
    let stmts = block(&body);
    assert_eq!(params(stmts[0]), [None, None]);
    assert_eq!(params(stmts[1]), [Some(class("String")), None]);
}
