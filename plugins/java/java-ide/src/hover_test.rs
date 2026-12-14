use std::path::{Path, PathBuf};
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Project, SourceFile};

const CART: &str = r#"package shop;

import java.util.List;

/**
 * A cart of {@link Item}s.
 *
 * @param <T> what it holds
 */
@Deprecated
public class Cart<T extends Item> {
    /** The most a cart holds. */
    public static final int LIMIT = 10, SPARE = 2;
    private List<T> items; // what it holds

    /**
     * Adds {@code item}.
     *
     * @param item the item
     * @return whether it was added
     * @throws IllegalStateException when full
     */
    public synchronized boolean add(final T item) /* never null */ throws IllegalStateException {
        if (item == null) { return false; }
        int count = items.size();
        items.forEach(x -> x.weigh());
        return count < LIMIT;
    }

    @SuppressWarnings({
        "unchecked",
    })
    static <K,
            V> void wrapped(
        @Deprecated K key,
        V value) {}

    enum Size { SMALL, LARGE }

    interface Listener { void added(Item item); }
}
"#;

const ITEM: &str = "package shop;
public class Item { public int weigh() { return 1; } }
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    for class in [
        "java.lang.Object",
        "java.util.List",
        "java.lang.IllegalStateException",
    ] {
        classes.add_class(class);
    }
    let files = [("/src/shop/Cart.java", CART), ("/src/shop/Item.java", ITEM)]
        .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

/// The hover at the `nth` (from 0) `name` of Cart.java, and the text it is about.
fn hover(name: &str, nth: usize) -> Option<(String, String)> {
    let project = project();
    let file = project
        .file(Path::new("/src/shop/Cart.java"))
        .expect("cart");
    let offset = CART
        .match_indices(name)
        .filter(|(at, _)| {
            let before = CART[..*at].chars().next_back();
            let after = CART[at + name.len()..].chars().next();
            !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
                && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
        })
        .nth(nth)
        .map(|(at, _)| at)
        .expect("name");
    let found = project.hover(file, offset + 1)?;
    Some((found.markdown, CART[found.start..found.end].to_string()))
}

#[test]
fn a_class_shows_its_header_package_and_javadoc() {
    let (markdown, about) = hover("Cart", 0).expect("hover");
    assert_eq!(about, "Cart");
    assert_eq!(
        markdown,
        "<code>shop</code>\n\n```java\n@Deprecated\npublic class Cart<T extends Item>\n```\n\n\
         A cart of <code>Item</code>s.\n\n**Parameters:**\n- <code>&lt;T&gt;</code> – what it holds"
    );
    // From a use in another file's terms: the same.
    let item = hover("Item", 1).expect("item");
    assert_eq!(
        item.0,
        "<code>shop</code>\n\n```java\npublic class Item\n```"
    );
}

#[test]
fn a_method_shows_its_signature_without_comments_or_body() {
    let (markdown, _) = hover("add", 0).expect("add");
    assert_eq!(
        markdown,
        "<code>shop.Cart</code>\n\n```java\n\
         public synchronized boolean add(final T item) throws IllegalStateException\n```\n\n\
         Adds <code>item</code>.\n\n\
         **Parameters:**\n- <code>item</code> – the item\n\n\
         **Returns:** whether it was added\n\n\
         **Throws:**\n- <code>IllegalStateException</code> – when full"
    );
    let added = hover("added", 1).expect("abstract");
    assert_eq!(
        added.0,
        "<code>shop.Cart.Listener</code>\n\n```java\nvoid added(Item item)\n```"
    );
}

#[test]
fn wrapped_lists_close_up_and_annotations_get_their_own_lines() {
    let (markdown, _) = hover("wrapped", 0).expect("wrapped");
    assert_eq!(
        markdown,
        "<code>shop.Cart</code>\n\n```java\n@SuppressWarnings({\"unchecked\",})\n\
         static <K, V> void wrapped(@Deprecated K key, V value)\n```"
    );
}

#[test]
fn fields_show_their_type_and_constants_their_value() {
    let (markdown, _) = hover("LIMIT", 1).expect("a use of LIMIT");
    assert_eq!(
        markdown,
        "<code>shop.Cart</code>\n\n```java\npublic static final int LIMIT = 10\n```\n\n\
         The most a cart holds."
    );
    let spare = hover("SPARE", 0).expect("SPARE");
    assert!(
        spare.0.contains("public static final int SPARE = 2\n"),
        "{}",
        spare.0
    );
    let items = hover("items", 1).expect("items");
    assert_eq!(
        items.0,
        "<code>shop.Cart</code>\n\n```java\nprivate List<T> items\n```"
    );
    let small = hover("SMALL", 0).expect("enum constant");
    assert_eq!(
        small.0,
        "<code>shop.Cart.Size</code>\n\n```java\nSize SMALL\n```"
    );
}

#[test]
fn variables_and_type_parameters_show_how_they_are_declared() {
    let (local, _) = hover("count", 1).expect("count");
    assert_eq!(local, "```java\nint count\n```");
    // In the Javadoc twice and `{@code item}`, declared, then used.
    let (param, about) = hover("item", 4).expect("a use of item");
    assert_eq!(about, "item");
    assert_eq!(
        param,
        "<code>shop.Cart</code>\n\n```java\nfinal T item\n```"
    );
    let (lambda, _) = hover("x", 1).expect("x");
    assert_eq!(lambda, "```java\nx\n```");
    let (type_parameter, _) = hover("T", 1).expect("T");
    assert_eq!(
        type_parameter,
        "<code>shop.Cart</code>\n\n```java\nT extends Item\n```"
    );
}

#[test]
fn what_the_sources_do_not_declare_has_no_hover() {
    assert_eq!(
        hover("List", 0),
        None,
        "the JDK's classes are described elsewhere"
    );
    assert_eq!(hover("size", 0), None);
    assert_eq!(hover("forEach", 0), None);
}
