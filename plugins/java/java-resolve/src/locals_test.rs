use devforge_java_hir::{Body, Expr, ExprId, Pat, PatId, Stmt};
use devforge_java_syntax::kinds::METHOD_DECL;

use super::{BodyNames, ClassAt, NameRef};

/// The body of the method `m` in class text `members`, with its names resolved.
fn resolve(members: &str) -> (Body, BodyNames) {
    let text = format!("class A {{ {members} }}");
    let root = devforge_java_parser::parse(&text).syntax();
    let method = root
        .descendants()
        .find(|n| n.kind() == METHOD_DECL)
        .expect("method");
    let (body, _) = Body::lower(&method);
    let names = BodyNames::resolve(&body);
    (body, names)
}

/// What each use of `name` stands for, in the order the walk met them: the name of the
/// variable bound, or `outside`.
fn uses(body: &Body, names: &BodyNames, name: &str) -> Vec<String> {
    let mut found: Vec<(ExprId, String)> = body
        .exprs()
        .filter(|(_, e)| matches!(e, Expr::Name(n) if n == name))
        .map(|(id, _)| {
            let what = match names.name(id) {
                Some(NameRef::Local(pat)) => binding(body, pat),
                Some(NameRef::Outside) => "outside".to_string(),
                None => "unwalked".to_string(),
            };
            (id, what)
        })
        .collect();
    found.sort_by_key(|(id, _)| *id);
    found.into_iter().map(|(_, what)| what).collect()
}

/// A binding's name and type, to tell same-named ones apart: `s:String`.
fn binding(body: &Body, pat: PatId) -> String {
    match &body[pat] {
        Pat::Bind { name, ty, .. } => format!(
            "{}:{}",
            name.clone().unwrap_or_default(),
            match ty {
                Some(devforge_java_stubs::TypeRef::Class(c)) => c.name.clone(),
                Some(devforge_java_stubs::TypeRef::Primitive(p)) => p.keyword().to_string(),
                Some(_) => "?".into(),
                None => "var".into(),
            }
        ),
        other => format!("{other:?}"),
    }
}

#[test]
fn locals_and_parameters_are_in_scope_where_declared() {
    let (body, names) = resolve(
        "void m(int a) { a++; b++; int b = a; b++; { int c = 1; c++; } c++; for (int i = 0; i < 3; i++) { i++; } i++; }",
    );
    assert_eq!(uses(&body, &names, "a"), ["a:int", "a:int"]);
    assert_eq!(
        uses(&body, &names, "b"),
        ["outside", "b:int"],
        "not before its declaration"
    );
    assert_eq!(
        uses(&body, &names, "c"),
        ["c:int", "outside"],
        "not after its block"
    );
    assert_eq!(
        uses(&body, &names, "i"),
        ["i:int", "i:int", "i:int", "outside"]
    );
}

#[test]
fn pattern_variables_follow_the_flow() {
    let (body, names) = resolve(
        "void m(Object o) {\n\
           if (o instanceof String s && s.isEmpty()) { s.trim(); } else { s.trim(); }\n\
           if (!(o instanceof Integer n)) { n.toString(); } else { n.intValue(); }\n\
           if (!(o instanceof Long l)) return;\n\
           l.intValue();\n\
           boolean b = o instanceof Short x || x.intValue() > 0;\n\
           boolean c = !(o instanceof Byte y) || y.intValue() > 0;\n\
           int z = o instanceof Character ch ? ch.charValue() : 0;\n\
           while (!(o instanceof Double d)) { o = null; }\n\
           d.intValue();\n\
         }",
    );
    assert_eq!(
        uses(&body, &names, "s"),
        ["s:String", "s:String", "outside"],
        "in the && and the then branch only"
    );
    assert_eq!(
        uses(&body, &names, "n"),
        ["outside", "n:Integer"],
        "when false: the else branch"
    );
    assert_eq!(
        uses(&body, &names, "l"),
        ["l:Long"],
        "after an if that cannot complete"
    );
    assert_eq!(
        uses(&body, &names, "x"),
        ["outside"],
        "|| sees the left's false ones"
    );
    assert_eq!(uses(&body, &names, "y"), ["y:Byte"]);
    assert_eq!(uses(&body, &names, "ch"), ["ch:Character"]);
    assert_eq!(
        uses(&body, &names, "d"),
        ["d:Double"],
        "after a while without a break"
    );
}

#[test]
fn switches_lambdas_catches_resources_and_labels() {
    let (body, names) = resolve(
        "void m(Object o) throws Exception {\n\
           int r = switch (o) { case String s when s.length() > 1 -> s.length(); case Integer s -> s; default -> 0; };\n\
           java.util.function.Function<String, Integer> f = s -> s.length();\n\
           try (var in = open(); var out = in.next()) { in.read(); } catch (Exception e) { e.printStackTrace(); }\n\
           e.toString();\n\
           outer: for (int i = 0; i < 2; i++) { for (;;) { break outer; } }\n\
         }",
    );
    assert_eq!(
        uses(&body, &names, "s"),
        ["s:String", "s:String", "s:Integer", "s:var"],
        "each case's own, then the lambda's"
    );
    assert_eq!(
        uses(&body, &names, "in"),
        ["in:var", "in:var"],
        "a resource is seen by the next one and the body"
    );
    assert_eq!(uses(&body, &names, "e"), ["e:Exception", "outside"]);
    let (break_stmt, labeled) = names
        .labels
        .iter()
        .next()
        .map(|(a, b)| (*a, *b))
        .expect("a label");
    assert!(matches!(body[break_stmt], Stmt::Break(Some(_))));
    assert!(matches!(body[labeled], Stmt::Labeled { .. }));
}

#[test]
fn local_classes_are_named_in_their_scope_and_inner_names_shadow_outer_ones() {
    let (body, names) = resolve(
        "void m() { class Local {} Local a = new Local(); Runnable r = () -> { int a = 1; a++; }; a.hashCode(); }",
    );
    assert_eq!(names.expr_classes.len(), 1, "new Local()");
    assert_eq!(names.pat_classes.len(), 1, "Local a");
    assert_eq!(uses(&body, &names, "a"), ["a:int", "a:Local"]);
}

#[test]
fn classes_in_a_body_keep_the_variables_in_scope_where_they_are_declared() {
    let (body, names) = resolve(
        "void m(int a) { int b = 1; Runnable r = new Runnable() { public void run() {} }; class L {} int c = 2; }",
    );
    let anonymous = body
        .exprs()
        .find(|(_, e)| {
            matches!(
                e,
                Expr::New {
                    anonymous: true,
                    ..
                }
            )
        })
        .map(|(id, _)| ClassAt::Anonymous(id))
        .expect("anonymous class");
    let local = body
        .stmts()
        .find(|(_, s)| matches!(s, Stmt::LocalClass { .. }))
        .map(|(id, _)| ClassAt::Local(id))
        .expect("local class");
    let seen = |at: ClassAt, name: &str| names.class_scope(at, name).map(|p| binding(&body, p));
    assert_eq!(seen(anonymous, "a").as_deref(), Some("a:int"));
    assert_eq!(seen(anonymous, "b").as_deref(), Some("b:int"));
    assert_eq!(
        seen(anonymous, "r"),
        Some("r:Runnable".into()),
        "its own initializer's variable"
    );
    assert_eq!(seen(local, "r"), Some("r:Runnable".into()));
    assert_eq!(seen(local, "c"), None, "declared after the class");
    assert_eq!(seen(local, "x"), None);
}
