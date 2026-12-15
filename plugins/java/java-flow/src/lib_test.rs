use devforge_java_hir::{Body, BodySourceMap};
use devforge_java_syntax::kinds::*;

use super::{Problem, check};

/// The problems of method `m` in a class around `method`, each as its kind and the text it
/// is about.
fn problems(method: &str) -> Vec<(&'static str, String)> {
    let text =
        format!("class C {{ static final boolean DEBUG = false; boolean flag;\n{method}\n}}");
    let root = devforge_java_parser::parse(&text).syntax();
    let owner = root
        .descendants()
        .find(|n| {
            n.kind() == METHOD_DECL
                && n.children()
                    .find(|c| c.kind() == NAME)
                    .is_some_and(|n| n.text().to_string().trim() == "m")
        })
        .expect("method m");
    let returns_value = !owner
        .children()
        .any(|c| c.kind() == PRIMITIVE_TYPE && c.text().to_string().trim() == "void");
    let (body, map): (Body, BodySourceMap) = Body::lower(&owner);
    let maybe_constant = |name: &str| name.chars().all(|c| c.is_ascii_uppercase() || c == '_');
    check(&body, returns_value, &maybe_constant)
        .into_iter()
        .map(|problem| match problem {
            Problem::Unreachable(stmt) => {
                let (_, range) = map.stmt_syntax(stmt).expect("stmt");
                ("unreachable", text[range].trim().to_string())
            }
            Problem::MissingReturn => ("missing-return", String::new()),
            Problem::Unassigned { expr, name } => {
                let (_, range) = map.expr_syntax(expr).expect("expr");
                assert_eq!(text[range].trim(), name);
                ("unassigned", name)
            }
        })
        .collect()
}

fn none(method: &str) {
    assert_eq!(problems(method), [], "{method}");
}

fn one(method: &str, kind: &'static str, about: &str) {
    assert_eq!(problems(method), [(kind, about.to_string())], "{method}");
}

#[test]
fn a_statement_after_a_jump_is_unreachable() {
    one("void m() { return; f(); }", "unreachable", "f();");
    one(
        "void m() { throw new E(); int x = 1; }",
        "unreachable",
        "int x = 1;",
    );
    one(
        "void m() { while (true) { break; g(); } }",
        "unreachable",
        "g();",
    );
    one(
        "void m() { for (;;) { continue; } f(); }",
        "unreachable",
        "f();",
    );
    one("void m() { while (true) {} f(); }", "unreachable", "f();");
    one(
        "void m() { do { return; } while (flag); f(); }",
        "unreachable",
        "f();",
    );
    one(
        "void m() { while (false) { f(); } }",
        "unreachable",
        "{ f(); }",
    );
    // One problem for a run of unreachable statements.
    one("void m() { return; f(); g(); }", "unreachable", "f();");
}

#[test]
fn an_if_is_never_dead_code_and_loops_can_end() {
    none("void m() { if (false) { f(); } g(); }");
    none("void m() { if (true) return; f(); }");
    none("void m() { while (flag) { if (flag) break; } f(); }");
    none("void m() { while (true) { if (flag) break; } f(); }");
    none("void m() { a: { if (flag) break a; return; } f(); }");
    none("void m() { outer: while (true) { while (true) { break outer; } } f(); }");
    none("void m() { for (String s : list) { return; } f(); }");
    none("void m() { do { if (flag) continue; return; } while (flag); f(); }");
}

#[test]
fn a_method_that_returns_a_value_must_not_run_off_its_end() {
    one("int m() { if (flag) return 1; }", "missing-return", "");
    one(
        "int m() { while (flag) { return 1; } }",
        "missing-return",
        "",
    );
    one(
        "int m(E e) { switch (e) { case A: return 1; case B: return 2; } }",
        "missing-return",
        "",
    );
    none("int m() { if (flag) return 1; else return 2; }");
    none("int m() { while (true) { if (flag) return 1; } }");
    none("int m() { for (;;) {} }");
    none("int m() { throw new E(); }");
    none("int m() { try { return 1; } finally { f(); } }");
    none("int m() { try { f(); } finally { throw new E(); } }");
    none("int m() { try { return f(); } catch (E e) { throw e; } }");
    none("int m(Object o) { switch (o) { case String s: return 1; default: return 2; } }");
    none(
        "int m(Object o) { switch (o) { case String s -> { return 1; } case Object x -> { return 2; } } }",
    );
    none("int m(int i) { return switch (i) { case 1 -> 1; default -> { yield 2; } }; }");
    none("void m() { if (flag) return; }");
    none("int m() { synchronized (this) { return 1; } }");
}

#[test]
fn a_local_must_be_assigned_on_every_path_before_it_is_read() {
    one("void m() { int x; f(x); }", "unassigned", "x");
    one(
        "void m() { int x; if (flag) x = 1; f(x); }",
        "unassigned",
        "x",
    );
    one(
        "void m() { int x; while (flag) { x = 1; } f(x); }",
        "unassigned",
        "x",
    );
    one("void m() { int x; x++; }", "unassigned", "x");
    one("void m() { int x; x += 1; }", "unassigned", "x");
    one(
        "void m() { int x; try { x = f(); } catch (E e) { } f(x); }",
        "unassigned",
        "x",
    );
    one(
        "void m() { int x; Runnable r = () -> f(x); x = 1; }",
        "unassigned",
        "x",
    );
    one(
        "void m(int i) { int x; switch (i) { case 1: x = 1; break; case 2: x = 2; } f(x); }",
        "unassigned",
        "x",
    );
    // Once per path.
    one("void m() { int x; f(x); f(x); }", "unassigned", "x");
}

#[test]
fn assignments_on_every_path_count() {
    none("void m() { int x; if (flag) x = 1; else x = 2; f(x); }");
    none("void m() { int x; x = 1; f(x); }");
    none("void m() { int x = 1; f(x); }");
    none("void m() { int x; if (flag) { x = 1; } else { return; } f(x); }");
    none("void m() { int x; while (true) { x = 1; break; } f(x); }");
    none("void m() { int x; do { x = 1; } while (flag); f(x); }");
    none("void m() { int x; try { x = f(); } catch (E e) { x = 0; } f(x); }");
    none("void m() { int x; try { f(); } finally { x = 1; } f(x); }");
    none("void m() { int x; if (flag && (x = 1) > 0) f(x); }");
    none("void m() { int x; if (!flag || (x = 1) > 0) return; f(x); }");
    none("void m() { boolean b; if (flag ? (b = true) : (b = false)) f(b); }");
    none("void m(int i) { int x; switch (i) { case 1: x = 1; break; default: x = 2; } f(x); }");
    none("void m(int i) { int x; switch (i) { case 1 -> x = 1; default -> x = 2; } f(x); }");
    none(
        "void m(int i) { int x = switch (i) { case 1 -> { int y; y = 2; yield y; } default -> 3; }; f(x); }",
    );
    none("void m() { int x; for (x = 0; x < 3; x++) {} f(x); }");
    none("void m() { final boolean on = true; int x; while (on) { x = 1; break; } f(x); }");
    none("void m() { int x; if (false) f(x); }");
    // A field of the same name, once the local is out of scope.
    none("void m() { { int flag; } f(flag); }");
    // A lambda's own locals.
    none("void m() { Runnable r = () -> { int y; y = 1; f(y); }; }");
}

#[test]
fn a_condition_that_may_be_a_constant_field_leaves_the_body_alone() {
    none("void m() { int x; if (DEBUG) x = 1; f(x); }");
    none("void m() { while (Config.ON) {} f(); }");
    none("int m() { while (ON) { f(); } }");
}
