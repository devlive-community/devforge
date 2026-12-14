use devforge_java_stubs::parse_stub;

use super::{ClassPath, ClassSet};

#[test]
fn classes_and_their_packages_are_known_member_classes_by_binary_name() {
    let mut set = ClassSet::new();
    set.add_stub(&parse_stub(
        "package a.b; public class Outer { static class Inner { class Deep {} } }",
        "Outer",
    ));
    set.add_class("java.util.List");
    assert!(set.has_class("a.b.Outer"));
    assert!(set.has_class("a.b.Outer$Inner"));
    assert!(set.has_class("a.b.Outer$Inner$Deep"));
    assert!(!set.has_class("a.b.Inner"));
    assert!(set.has_package("a.b") && set.has_package("a") && set.has_package("java"));
    assert!(!set.has_package("a.b.Outer"));

    set.add_stub(&parse_stub(
        "module m { exports p.api; exports p.internal to friend; }",
        "module-info",
    ));
    assert_eq!(set.module_packages("m"), ["p.api"]);
    assert!(set.module_packages("none").is_empty());
}

#[test]
fn packages_list_their_classes_and_subpackages() {
    let mut classes = ClassSet::new();
    for class in [
        "java.util.List",
        "java.util.Map",
        "java.util.Map$Entry",
        "java.util.concurrent.Future",
        "java.lang.String",
        "Main",
    ] {
        classes.add_class(class);
    }
    assert_eq!(
        classes.classes_in("java.util"),
        ["java.util.List", "java.util.Map"]
    );
    assert_eq!(classes.classes_in(""), ["Main"]);
    assert!(classes.classes_in("java").is_empty());
    assert_eq!(classes.packages_in("java"), ["java.lang", "java.util"]);
    assert_eq!(classes.packages_in("java.util"), ["java.util.concurrent"]);
    assert_eq!(classes.packages_in(""), ["java"]);
}
