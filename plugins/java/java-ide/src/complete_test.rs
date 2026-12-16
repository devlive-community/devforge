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
        "java.lang.Integer",
        "java.util.Map",
    ] {
        classes.add_class(class);
    }
    let files = [
        ("/src/shop/Shop.java", SHOP),
        ("/src/shop/Prices.java", PRICES),
        ("/src/shop/Item.java", ITEM),
        // A List is an Iterable: a `for` goes over it.
        (
            "/jdk/java/util/List.java",
            "package java.util; public interface List<E> extends Iterable<E> {}",
        ),
        (
            "/jdk/java/lang/Iterable.java",
            "package java.lang; public interface Iterable<T> {}",
        ),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

/// The labels offered with `typed` written in place of `/*HERE*/` in Shop.java, the cursor at
/// its end; postfix templates left out.
fn offered(typed: &str) -> Vec<String> {
    items(typed)
        .into_iter()
        .filter(|(_, kind, ..)| *kind != "snippet")
        .map(|(label, ..)| label)
        .collect()
}

fn items(typed: &str) -> Vec<(String, &'static str, Option<String>, String)> {
    completions(typed)
        .into_iter()
        .map(|c| (c.label, c.kind, c.detail, c.insert))
        .collect()
}

/// What is offered with `typed` written in place of `/*HERE*/`, the cursor at `|` in it or at
/// its end.
fn completions(typed: &str) -> Vec<super::Completion> {
    let project = project();
    let at = typed.find('|').unwrap_or(typed.len());
    let typed = typed.replace('|', "");
    let text = SHOP.replace("/*HERE*/", &typed);
    let offset = SHOP.find("/*HERE*/").expect("here") + at;
    let file = SourceFile::parse(PathBuf::from("/src/shop/Shop.java"), text);
    project.complete(&file, offset)
}

/// The labels offered with `typed` in place of `/*HERE*/`, up to the first that is no
/// variable, field or method: those the expected type ranks first.
fn ranked(typed: &str) -> Vec<String> {
    offered(typed).into_iter().take(4).collect()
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
    let of = completions("Item.").remove(0);
    assert_eq!(
        (of.insert.as_str(), of.snippet),
        ("of(${1})${0}", true),
        "the arguments are typed between the parentheses"
    );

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

#[test]
fn what_fits_the_expected_type_comes_first() {
    // An int is expected: the int variables and members first, in their order.
    assert_eq!(
        ranked("int n = |;"),
        ["local", "at", "LIMIT", "old"],
        "then the rest as before"
    );
    let rest = offered("int n = |;");
    assert!(
        rest.iter().position(|l| l == "item") > rest.iter().position(|l| l == "size()"),
        "an Item does not fit an int: {rest:?}"
    );
    // A return of the method's type, T: what is a T (or an Item it extends? no: T is no class).
    assert_eq!(
        offered("return |")[0],
        "item",
        "T expects nothing: the order stands"
    );
    // An argument: `Item.of(int)` takes an int.
    assert_eq!(ranked("Item.of(|)")[0], "local");
    // The right of an assignment takes the type of its left.
    assert_eq!(ranked("item = |;")[0], "item");
    // `new` makes what the variable is declared as: the class first.
    assert_eq!(offered("Item made = new |")[0], "Item");
    // A boxed type takes its primitive, and a wider primitive a narrower one.
    assert_eq!(ranked("Integer boxed = |;")[0], "local");
    assert_eq!(ranked("long wide = |;")[0], "local");
}

#[test]
fn postfix_templates_wrap_the_expression_before_the_dot() {
    let found = completions("item.");
    let postfix: Vec<&str> = found
        .iter()
        .filter(|c| c.kind == "snippet")
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(
        postfix,
        ["var", "null", "nn", "return", "sout", "par", "cast"],
        "an Item is no boolean, array or Iterable"
    );
    let var = found.iter().find(|c| c.label == "var").expect("var");
    let start = SHOP.find("/*HERE*/").expect("here");
    assert_eq!(
        (var.insert.as_str(), var.start, var.detail.as_deref()),
        (
            "Item ${1:item} = item;${0}",
            Some(start),
            Some("Item item = item;")
        )
    );
    let nn = found.iter().find(|c| c.label == "nn").expect("nn");
    assert_eq!(nn.insert, "if (item != null) \\{\n\t${0}\n\\}");

    let boolean = completions("(local > 1).");
    let labels: Vec<&str> = boolean
        .iter()
        .filter(|c| c.kind == "snippet")
        .map(|c| c.label.as_str())
        .collect();
    assert_eq!(
        labels,
        [
            "var", "if", "else", "while", "return", "sout", "not", "par", "cast"
        ]
    );
    let var = boolean.iter().find(|c| c.label == "var").expect("var");
    assert_eq!(var.insert, "boolean ${1:value} = (local > 1);${0}");

    // Inside an expression only those that make one.
    let inner: Vec<String> = completions("int n = item.|;")
        .into_iter()
        .filter(|c| c.kind == "snippet")
        .map(|c| c.label)
        .collect();
    assert_eq!(inner, ["par", "cast"]);
    // A method call names the variable after what it gets.
    let call = completions("item.weigh().");
    let var = call.iter().find(|c| c.label == "var").expect("var");
    assert_eq!(var.insert, "int ${1:value} = item.weigh();${0}");
}

#[test]
fn for_templates_take_the_element_type() {
    let found = completions("items.");
    let each = found
        .iter()
        .find(|c| c.label == "for")
        .expect("for over a List");
    assert_eq!(each.insert, "for (T ${1:item} : items) \\{\n\t${0}\n\\}");
    let array = completions("String[] names = null;\n        names.");
    let labels: Vec<&str> = array
        .iter()
        .filter(|c| c.kind == "snippet")
        .map(|c| c.label.as_str())
        .collect();
    assert!(
        labels.contains(&"fori") && labels.contains(&"for"),
        "{labels:?}"
    );
    let fori = array.iter().find(|c| c.label == "fori").expect("fori");
    assert_eq!(
        fori.insert,
        "for (int ${1:i} = 0; ${1:i} < names.length; ${1:i}++) \\{\n\t${0}\n\\}"
    );
}

#[test]
fn a_lambda_parameter_is_offered_in_the_initializer_around_it() {
    let found = offered("java.util.function.IntUnaryOperator f = x -> |");
    assert!(found.contains(&"x".to_string()), "{found:?}");
    assert!(
        !found.contains(&"f".to_string()),
        "not in its own initializer: {found:?}"
    );
}

#[test]
fn classes_not_imported_are_offered_with_their_import() {
    let project = project();
    let typed = "Ma";
    let text = SHOP.replace("/*HERE*/", typed);
    let offset = SHOP.find("/*HERE*/").expect("here") + typed.len();
    let file = SourceFile::parse(PathBuf::from("/src/shop/Shop.java"), text.clone());
    let found = project.completions(&file, offset);
    let map = found.items.iter().find(|c| c.label == "Map").expect("Map");
    assert_eq!(map.detail.as_deref(), Some("java.util"));
    // After the last import, the static ones before it.
    let after =
        text.find("import java.util.List;").expect("import") + "import java.util.List;".len();
    assert_eq!(
        map.edits,
        [super::Edit {
            start: after,
            end: after,
            insert: "\nimport java.util.Map;".to_string()
        }]
    );
    // What the file sees already needs no import, and comes once.
    let list = completions("Li");
    let lists: Vec<_> = list.iter().filter(|c| c.label == "List").collect();
    assert_eq!(lists.len(), 1);
    assert!(lists[0].edits.is_empty());
    assert!(
        completions("Str").iter().all(|c| c.edits.is_empty()),
        "java.lang needs none"
    );
    // Nothing typed: the classes to import come with the first letter.
    let nothing = project.completions(
        &SourceFile::parse(
            PathBuf::from("/src/shop/Shop.java"),
            SHOP.replace("/*HERE*/", ""),
        ),
        SHOP.find("/*HERE*/").expect("here"),
    );
    assert!(nothing.incomplete);
    assert!(nothing.items.iter().all(|c| c.edits.is_empty()));
}

#[test]
fn imports_go_in_order_after_the_package_or_first() {
    let mut classes = ClassSet::new();
    for class in [
        "java.util.Map",
        "java.util.ArrayList",
        "jdk.internal.Hidden",
        "java.io.File",
    ] {
        classes.add_class(class);
    }
    classes.add_module_package("java.base", "java.util");
    classes.add_module_package("java.base", "java.io");
    classes.add_module_package("java.base", "jdk.internal");
    classes.add_export("java.base", "java.util");
    classes.add_export("java.base", "java.io");
    let project = Project::new(classes, Vec::new());
    let ask = |text: &str, typed: &str| {
        let at = text.find("/*HERE*/").expect("here");
        let file = SourceFile::parse(
            PathBuf::from("/src/a/A.java"),
            text.replace("/*HERE*/", typed),
        );
        project.completions(&file, at + typed.len()).items
    };
    // Between the imports, by name.
    let text = "package a;\n\nimport java.io.File;\nimport java.util.Map;\n\nclass A { /*HERE*/ }";
    let found = ask(text, "Arr");
    let array = found
        .iter()
        .find(|c| c.label == "ArrayList")
        .expect("ArrayList");
    let at = text.find("import java.util.Map;").expect("map");
    assert_eq!(
        (array.edits[0].start, array.edits[0].insert.as_str()),
        (at, "import java.util.ArrayList;\n")
    );
    // After the package when there is no import, first when there is no package.
    let text = "package a;\nclass A { /*HERE*/ }";
    let found = ask(text, "Fi");
    let edit = &found
        .iter()
        .find(|c| c.label == "File")
        .expect("File")
        .edits[0];
    assert_eq!(
        (edit.start, edit.insert.as_str()),
        ("package a;".len(), "\n\nimport java.io.File;\n")
    );
    let text = "class A { /*HERE*/ }";
    let found = ask(text, "Fi");
    let edit = &found
        .iter()
        .find(|c| c.label == "File")
        .expect("File")
        .edits[0];
    assert_eq!(
        (edit.start, edit.insert.as_str()),
        (0, "import java.io.File;\n\n")
    );
    // A package its module keeps is not offered.
    assert!(ask(text, "Hid").iter().all(|c| c.label != "Hidden"));
    // Matched as the editor does: the first letter, then the rest in order.
    assert!(ask(text, "AL").iter().any(|c| c.label == "ArrayList"));
    assert!(ask(text, "rL").iter().all(|c| c.label != "ArrayList"));
}
