use devforge_java_hir::ItemTree;
use devforge_java_stubs::{Modifiers, parse_stub};

use super::{Access, ModuleGraph, package_of, top_level_of};
use crate::class_path::ClassSet;

fn module(text: &str) -> devforge_java_stubs::ModuleStub {
    parse_stub(text, "module-info").module.expect("a module")
}

fn graph() -> ModuleGraph {
    let mut graph = ModuleGraph::new();
    graph.add(
        &module("module java.base { exports java.lang; exports jdk.internal.misc to app; }"),
        ["java.lang".to_string(), "jdk.internal.misc".to_string()],
    );
    graph.add(
        &module("module api { requires transitive model; exports api.pub; }"),
        ["api.pub".to_string(), "api.impl".to_string()],
    );
    graph.add(
        &module("module model { exports model; }"),
        ["model".to_string()],
    );
    graph.add(&module("module app { requires api; }"), ["app".to_string()]);
    graph.add(&module("module lonely { }"), ["lonely".to_string()]);
    graph.add_automatic("legacy", ["legacy.util".to_string()]);
    graph
}

#[test]
fn modules_read_what_they_require_transitively_and_see_what_is_exported() {
    let g = graph();
    assert!(g.reads(Some("app"), "api"));
    assert!(g.reads(Some("app"), "model"), "through requires transitive");
    assert!(g.reads(Some("app"), "java.base"));
    assert!(!g.reads(Some("app"), "lonely"));
    assert!(!g.reads(Some("model"), "api"));
    assert!(
        g.reads(None, "lonely"),
        "the unnamed module reads every module"
    );
    assert!(
        g.reads(Some("legacy"), "lonely"),
        "so does an automatic one"
    );

    assert!(g.package_visible(Some("app"), "api.pub"));
    assert!(!g.package_visible(Some("app"), "api.impl"), "not exported");
    assert!(g.package_visible(Some("api"), "api.impl"), "its own");
    assert!(
        g.package_visible(Some("app"), "jdk.internal.misc"),
        "exported to it"
    );
    assert!(
        !g.package_visible(Some("api"), "jdk.internal.misc"),
        "exported to another"
    );
    assert!(!g.package_visible(None, "jdk.internal.misc"));
    assert!(!g.package_visible(Some("app"), "lonely"), "not read");
    assert!(g.package_visible(Some("app"), "somewhere.on.the.classpath"));
    assert!(
        g.package_visible(None, "legacy.util"),
        "an automatic module exports all"
    );
    assert_eq!(g.module_of("model"), Some("model"));
}

#[test]
fn types_and_members_are_accessible_by_their_modifiers() {
    let mut set = ClassSet::new();
    set.add_sources(&[
        ItemTree::parse(
            "package p; public class Base { private int secret; protected void hook() {} void local() {} public static class Open {} static class Shut {} private class Hidden {} public interface Api { class Inside {} } }\nclass PackageOnly {}",
            "Base",
        )
        .0,
        ItemTree::parse("package q; public class Sub extends p.Base { class Inner {} }", "Sub").0,
        ItemTree::parse("package q; public class Stranger {}", "Stranger").0,
        ItemTree::parse("package api.impl; public class Impl {}", "Impl").0,
    ]);
    let access = Access::new(&set, None, None);
    assert!(access.type_accessible("q.Stranger", "p.Base"));
    assert!(!access.type_accessible("q.Stranger", "p.PackageOnly"));
    assert!(access.type_accessible("p.Base", "p.PackageOnly"));
    assert!(access.type_accessible("q.Stranger", "p.Base$Open"));
    assert!(!access.type_accessible("q.Stranger", "p.Base$Shut"));
    assert!(
        access.type_accessible("q.Stranger", "p.Base$Api$Inside"),
        "an interface's members are public"
    );
    assert!(!access.type_accessible("q.Sub", "p.Base$Hidden"));
    assert!(
        access.type_accessible("p.Base$Open", "p.Base$Hidden"),
        "within the same top-level class"
    );

    let private = Modifiers(Modifiers::PRIVATE);
    let protected = Modifiers(Modifiers::PROTECTED);
    let package = Modifiers::default();
    assert!(access.member_accessible("p.Base$Open", "p.Base", private));
    assert!(!access.member_accessible("q.Sub", "p.Base", private));
    assert!(
        access.member_accessible("q.Sub", "p.Base", protected),
        "a subclass"
    );
    assert!(
        access.member_accessible("q.Sub$Inner", "p.Base", protected),
        "inside a subclass"
    );
    assert!(!access.member_accessible("q.Stranger", "p.Base", protected));
    assert!(
        access.member_accessible("p.PackageOnly", "p.Base", protected),
        "the same package"
    );
    assert!(!access.member_accessible("q.Sub", "p.Base", package));

    let g = graph();
    let modular = Access::new(&set, Some(&g), Some("app".into()));
    assert!(
        !modular.type_accessible("app.Main", "api.impl.Impl"),
        "its package is not exported"
    );
    assert!(
        modular.type_accessible("app.Main", "q.Stranger"),
        "on the class path"
    );

    assert_eq!(package_of("a.b.C$D"), "a.b");
    assert_eq!(top_level_of("a.b.C$D$E"), "a.b.C");
}
