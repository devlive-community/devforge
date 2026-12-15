use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::holds_word;
use crate::{Place, Project, SourceFile};

const SHOP: &str = "package shop;
public class Shop {
    private int count;
    public void add(Item item) {
        count++;
        int count2 = count + item.weight;
        item.weigh();
    }
    int total() { return count; }
}
";

const ITEM: &str = "package shop;
public class Item {
    public int weight;
    public int weigh() { return weight; }
    static Item make() { Item made = new Item(); made.weigh(); return made; }
}
";

const OTHER: &str = "package other;
import shop.Item;
class Other {
    int weight;
    int read(Item item) { return item.weight + weight; }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    let files = [
        ("/src/shop/Shop.java", SHOP),
        ("/src/shop/Item.java", ITEM),
        ("/src/other/Other.java", OTHER),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

/// The usages of the `nth` occurrence of `word` in the file at `path`, each as `file:text
/// before it on its line`.
fn usages(path: &str, text: &str, word: &str, nth: usize) -> Vec<String> {
    let project = project();
    let offset = text.match_indices(word).nth(nth).expect("word").0;
    let file = SourceFile::parse(PathBuf::from(path), text.to_string());
    project
        .usages(&file, offset)
        .iter()
        .map(|p| shown(&project, p))
        .collect()
}

fn shown(project: &Project, place: &Place) -> String {
    let file = project.file(&place.path).expect("file");
    let line_start = file.text[..place.start].rfind('\n').map_or(0, |at| at + 1);
    let name = place
        .path
        .file_stem()
        .expect("stem")
        .to_string_lossy()
        .into_owned();
    format!("{name}:{}", file.text[line_start..place.start].trim_start())
}

#[test]
fn a_field_is_used_where_its_name_stands_for_it() {
    // From the declaration, and from a use: the same places, the declaration first.
    let expected = [
        "Item:public int ",
        "Item:public int weigh() { return ",
        "Shop:int count2 = count + item.",
        "Other:int read(Item item) { return item.",
    ];
    let from_declaration = usages("/src/shop/Item.java", ITEM, "weight", 0);
    let mut sorted = from_declaration.clone();
    sorted[1..].sort();
    let mut want = expected.map(str::to_string).to_vec();
    want[1..].sort();
    assert_eq!(sorted, want);
    let mut from_use = usages("/src/shop/Shop.java", SHOP, "weight", 0);
    from_use[1..].sort();
    assert_eq!(from_use, want);
    // Other's own field of that name is another declaration.
    let own = usages("/src/other/Other.java", OTHER, "weight", 2);
    assert_eq!(
        own,
        [
            "Other:int ",
            "Other:int read(Item item) { return item.weight + "
        ]
    );
}

#[test]
fn methods_classes_and_locals_have_usages() {
    let weigh = usages("/src/shop/Item.java", ITEM, "weigh(", 0);
    assert_eq!(weigh.len(), 3, "{weigh:?}");
    let item = usages("/src/shop/Item.java", ITEM, "Item", 0);
    assert!(item.iter().any(|u| u == "Other:import shop."), "{item:?}");
    assert!(
        item.iter().any(|u| u == "Shop:public void add("),
        "{item:?}"
    );
    // A local: in its body only, not the field of the same name.
    let made = usages("/src/shop/Item.java", ITEM, "made", 0);
    assert_eq!(made.len(), 3, "{made:?}");
    let count = usages("/src/shop/Shop.java", SHOP, "count", 0);
    assert_eq!(
        count.len(),
        4,
        "the field, count++, count + …, return count: {count:?}"
    );
}

#[test]
fn a_name_that_stands_for_nothing_has_no_usages() {
    let project = project();
    let text = "package shop; class Lost { void f() { nothing(); } }";
    let file = SourceFile::parse(PathBuf::from("/src/shop/Lost.java"), text.to_string());
    assert!(
        project
            .usages(&file, text.find("nothing").expect("nothing"))
            .is_empty()
    );
}

#[test]
fn words_are_whole() {
    assert!(holds_word("a count b", "count"));
    assert!(!holds_word("count2 recount", "count"));
    assert!(holds_word("(count)", "count"));
}
