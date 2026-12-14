use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_java_resolve::ClassSet;
use devforge_java_stubs::{ClassRef, Primitive, TypeArgument, TypeRef};

use super::type_text;
use crate::{Project, SourceFile};

const SHOP: &str = r#"package shop;

import static shop.Prices.TAX;
import java.util.List;

public class Shop<T extends Item> {
    static final int LIMIT = 3;
    private List<T> items;
    @Deprecated int old;

    int size() { return 0; }
    private void clear(int from, String... names) {}

    T first(int at) {
        int local = at;
        Item item = new Item();
        /*HERE*/
        for (int i = 0; i < at; i++) { int inner = i; }
        int later = 1;
        return null;
    }

    static class Basket { int count; }
}
"#;

const PRICES: &str = "package shop;
public class Prices {
  public static final int TAX = 7;
  public static int round(int x) { return x; }
  private static int secret;
  public int instance;
}
";

const ITEM: &str = "package shop;
public class Item {
  public int weight;
  public int weigh() { return weight; }
  private int hidden;
  public static Item of(int weight) { return null; }
  public enum Kind { SMALL, LARGE }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.lang.String",
        "java.util.List",
        "java.util.Map",
    ] {
        classes.add_class(class);
    }
    let files = [
        ("/src/shop/Shop.java", SHOP),
        ("/src/shop/Prices.java", PRICES),
        ("/src/shop/Item.java", ITEM),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

/// The labels offered with `typed` written in place of `/*HERE*/` in Shop.java, the cursor at
/// its end.
fn offered(typed: &str) -> Vec<String> {
    items(typed).into_iter().map(|(label, ..)| label).collect()
}

fn items(typed: &str) -> Vec<(String, &'static str, Option<String>, String)> {
    let project = project();
    let text = SHOP.replace("/*HERE*/", typed);
    let offset = SHOP.find("/*HERE*/").expect("here") + typed.len();
    let file = SourceFile::parse(PathBuf::from("/src/shop/Shop.java"), text);
    project
        .complete(&file, offset)
        .into_iter()
        .map(|c| (c.label, c.kind, c.detail, c.insert))
        .collect()
}

#[test]
fn a_simple_name_offers_variables_members_imports_and_types_nearest_first() {
    let labels = offered("lo");
    let position = |label: &str| {
        labels
            .iter()
            .position(|l| l == label)
            .unwrap_or_else(|| panic!("{label} in {labels:?}"))
    };
    for label in [
        "item",
        "local",
        "at",
        "LIMIT",
        "items",
        "old",
        "size()",
        "clear(int from, String... names)",
        "TAX",
        "Basket",
        "T",
        "Shop",
        "Item",
        "Prices",
        "List",
        "String",
        "Object",
    ] {
        position(label);
    }
    assert!(position("item") < position("local"), "the nearest first");
    assert!(
        position("at") < position("LIMIT"),
        "variables before fields"
    );
    assert!(position("LIMIT") < position("TAX"));
    assert!(position("TAX") < position("Basket"), "members before types");
    for hidden in ["later", "inner", "i", "Map", "round(int x)", "secret"] {
        assert!(
            !labels.contains(&hidden.to_string()),
            "{hidden} in {labels:?}"
        );
    }
}

#[test]
fn after_a_dot_a_value_offers_its_members_and_a_type_its_static_ones() {
    let labels = offered("item.");
    assert_eq!(
        labels,
        [
            "weight",
            "weigh()",
            "of(int weight)",
            "equals(Object)",
            "hashCode()",
            "toString()",
            "getClass()",
        ]
        .iter()
        .filter(|l| labels.contains(&l.to_string()))
        .map(|l| l.to_string())
        .collect::<Vec<_>>(),
        "its own members first"
    );
    assert!(!labels.contains(&"hidden".to_string()), "private elsewhere");

    let statics = offered("Item.");
    assert_eq!(statics, ["of(int weight)", "Kind"]);
    let enum_constants = items("Item.Kind.");
    assert_eq!(
        &enum_constants[..2],
        [
            (
                "SMALL".to_string(),
                "enumMember",
                Some("Item.Kind".to_string()),
                "SMALL".to_string()
            ),
            (
                "LARGE".to_string(),
                "enumMember",
                Some("Item.Kind".to_string()),
                "LARGE".to_string()
            ),
        ]
    );
    let own = offered("this.");
    assert!(
        own.contains(&"clear(int from, String... names)".to_string()),
        "{own:?}"
    );
    assert!(offered("Prices.").contains(&"round(int x)".to_string()));
    assert!(!offered("Prices.").contains(&"instance".to_string()));
}

#[test]
fn methods_insert_their_parentheses_unless_one_follows() {
    let found = items("item.we");
    let weigh = found.iter().find(|i| i.0 == "weigh()").expect("weigh");
    assert_eq!(
        (weigh.2.as_deref(), weigh.3.as_str()),
        (Some("int"), "weigh()")
    );
    let of = items("Item.");
    assert_eq!(of[0].3, "of(");

    let project = project();
    let text = SHOP.replace("/*HERE*/", "item.we();");
    let offset = SHOP.find("/*HERE*/").expect("here") + "item.we".len();
    let file = SourceFile::parse(PathBuf::from("/src/shop/Shop.java"), text);
    let found = project.complete(&file, offset);
    assert_eq!(
        found
            .iter()
            .find(|c| c.label == "weigh()")
            .map(|c| c.insert.as_str()),
        Some("weigh")
    );
}

#[test]
fn types_and_imports_offer_packages_and_classes() {
    let types = offered("java.util.");
    assert_eq!(types, ["List", "Map"]);
    let declared = offered("Ma");
    assert!(declared.contains(&"Basket".to_string()));

    let project = project();
    let text = "package shop;\nimport java.u\n";
    let file = SourceFile::parse(PathBuf::from("/src/shop/New.java"), text.to_string());
    let found: Vec<String> = project
        .complete(&file, text.find(".u").expect("u") + 2)
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert_eq!(
        found,
        ["lang", "util"],
        "the editor filters them by what is typed"
    );
    let text = "package shop;\nimport static shop.Prices.\n";
    let file = SourceFile::parse(PathBuf::from("/src/shop/New.java"), text.to_string());
    let found: Vec<String> = project
        .complete(&file, text.find("Prices.").expect("p") + 7)
        .into_iter()
        .map(|c| c.label)
        .collect();
    assert_eq!(found, ["TAX", "round(int x)"]);
    // An unsaved new file sees its package's classes.
    assert!(project.file(Path::new("/src/shop/New.java")).is_none());
}

#[test]
fn types_are_written_by_simple_name() {
    let list = TypeRef::Class(ClassRef {
        name: "java.util.List".into(),
        arguments: vec![
            TypeArgument::Type(TypeRef::Class(ClassRef::named("java.util.Map$Entry"))),
            TypeArgument::Extends(TypeRef::Variable("T".into())),
        ],
        outer: None,
    });
    assert_eq!(type_text(&list), "List<Map.Entry, ? extends T>");
    assert_eq!(
        type_text(&TypeRef::Array(Box::new(TypeRef::Primitive(
            Primitive::Int
        )))),
        "int[]"
    );
}
