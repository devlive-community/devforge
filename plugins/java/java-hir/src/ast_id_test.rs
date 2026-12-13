use devforge_java_syntax::kinds::*;

use super::{AstId, AstIdMap};

#[test]
fn declarations_outside_bodies_are_numbered_in_order() {
    let text = "import java.util.List;\n\
                class A {\n\
                  int x = 1, y;\n\
                  Runnable r = new Runnable() { public void run() {} };\n\
                  void m() { int local = 0; class Local {} }\n\
                  enum E { ONE, TWO }\n\
                }\n";
    let root = devforge_java_parser::parse(text).syntax();
    let map = AstIdMap::new(&root);
    let kinds: Vec<_> = (0..map.len())
        .map(|i| {
            map.get(AstId(u32::try_from(i).expect("small")))
                .expect("id")
                .0
        })
        .collect();
    assert_eq!(
        kinds,
        [
            IMPORT_DECL,
            CLASS_DECL,
            VARIABLE_DECLARATOR,
            VARIABLE_DECLARATOR,
            VARIABLE_DECLARATOR,
            METHOD_DECL,
            ENUM_DECL,
            ENUM_CONSTANT,
            ENUM_CONSTANT,
        ],
        "what the anonymous class and the method body declare is not counted"
    );
    let at = |needle: &str| u32::try_from(text.find(needle).expect("there")).expect("small");
    let method = map.by_name(at("m()")).expect("by its name");
    assert_eq!(map.get(method).expect("id").0, METHOD_DECL);
    let node = map.node(&root, method).expect("node");
    assert!(node.text().to_string().starts_with("void m()"));
    assert_eq!(map.by_name(at("java.util")).map(|id| id.0), Some(0));
}
