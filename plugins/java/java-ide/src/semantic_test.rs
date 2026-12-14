use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Project, SourceFile};

const SHOP: &str = "package shop;
import static shop.Prices.TAX;
import java.util.List;
public class Shop<T extends Item> implements Sized {
  static final int LIMIT = 3;
  private List<T> items;
  @Deprecated int old;
  public Shop(int start) { old = start; }
  @Deprecated static void legacy() {}
  int size() { return items.size(); }
  T first(int at, Runnable done) {
    int local = at + LIMIT + TAX;
    Runnable later = () -> done.run();
    this.old = local;
    legacy();
    Prices.round(Prices.TAX);
    items.forEach(x -> x.weigh());
    for (T each : items) { try { each.weigh(); } catch (RuntimeException e) { e.hashCode(); } }
    return items.get(at);
  }
}
interface Sized { int ZERO = 0; int size(); }
enum Color { RED, GREEN }
";

const PRICES: &str = "package shop;
public class Prices {
  public static final int TAX = 7;
  public static int round(int x) { return x; }
}
";

const ITEM: &str = "package shop;
public class Item { public int weigh() { return 1; } }
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.lang.Runnable",
        "java.lang.RuntimeException",
        "java.util.List",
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

/// The texts of Shop.java colored `style`, in order.
fn colored(style: &str) -> Vec<String> {
    let project = project();
    let file = project
        .file(Path::new("/src/shop/Shop.java"))
        .expect("shop");
    project
        .semantic_highlights(file)
        .into_iter()
        .filter(|h| h.style == style)
        .flat_map(|h| {
            h.spans
                .chunks(2)
                .map(|pair| SHOP[pair[0] as usize..pair[1] as usize].to_string())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn types_and_type_parameters_are_told_apart() {
    assert_eq!(
        colored("type"),
        words(&[
            "Prices",
            "List",
            "Shop",
            "Item",
            "Sized",
            "List",
            "Shop",
            "Runnable",
            "Runnable",
            "Prices",
            "Prices",
            "RuntimeException",
            "Sized",
            "Color",
        ])
    );
    assert_eq!(colored("type-parameter"), words(&["T", "T", "T", "T"]));
}

#[test]
fn fields_methods_and_parameters_are_colored_where_declared_and_used() {
    assert_eq!(
        colored("field"),
        words(&[
            "TAX", "LIMIT", "items", "old", "old", "items", "LIMIT", "TAX", "old", "TAX", "items",
            "items", "items", "ZERO", "RED", "GREEN",
        ])
    );
    assert_eq!(
        colored("method"),
        words(&[
            "legacy", "size", "size", "first", "run", "legacy", "round", "forEach", "weigh",
            "weigh", "hashCode", "get", "size",
        ])
    );
    assert_eq!(
        colored("parameter"),
        words(&["start", "start", "at", "done", "at", "done", "x", "x", "at"])
    );
}

#[test]
fn static_and_deprecated_members_are_marked() {
    assert_eq!(
        colored("static"),
        words(&[
            "TAX", "LIMIT", "legacy", "LIMIT", "TAX", "legacy", "round", "TAX", "ZERO", "RED",
            "GREEN",
        ])
    );
    assert_eq!(
        colored("deprecated"),
        words(&["old", "old", "legacy", "old", "legacy"])
    );
}

#[test]
fn statically_imported_fields_are_found_from_their_simple_names() {
    let project = project();
    let file = project
        .file(Path::new("/src/shop/Shop.java"))
        .expect("shop");
    let at = SHOP.find("+ TAX").expect("use") + 2;
    let found = project.declaration(file, at);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].path, PathBuf::from("/src/shop/Prices.java"));
    assert_eq!(&PRICES[found[0].start..found[0].end], "TAX");
}
