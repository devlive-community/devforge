use std::path::PathBuf;

use super::unused_declarations;
use crate::SourceFile;

const SHOP: &str = "package shop;
import java.io.Serializable;
class Shop implements Serializable {
    private static final long serialVersionUID = 1L;
    private int count = 0;
    private int kept, spare;
    @Inject private Object injected;
    @SuppressWarnings(\"unused\") private int quiet;

    int total(int price) {
        int tax = 2;
        int unused = price * tax;
        for (int i = 0; ; ) { break; }
        String label = \"x\";
        Runnable r = new Runnable() { public void run() { System.out.println(label); } };
        r.run();
        return price + kept;
    }

    private int helper() { return 1; }
    private void writeObject(java.io.ObjectOutputStream out) {}
    @SuppressWarnings(\"all\")
    private void silent() { int nothing = 1; }
}
";

const LOMBOK: &str = "package shop;
@Getter
class Bean {
    private int size;
}
";

/// The warnings of `text`: key and name.
fn warnings(text: &str) -> Vec<(&'static str, String)> {
    let file = SourceFile::parse(PathBuf::from("/src/shop/Shop.java"), text.to_string());
    unused_declarations(&file)
        .into_iter()
        .map(|d| (d.key, d.params["name"].clone()))
        .collect()
}

#[test]
fn locals_and_private_members_nothing_uses_are_warned_about() {
    assert_eq!(
        warnings(SHOP),
        [
            ("java.unused.field", "count".to_string()),
            ("java.unused.field", "spare".to_string()),
            ("java.unused.variable", "unused".to_string()),
            ("java.unused.method", "helper".to_string()),
        ]
    );
}

#[test]
fn members_of_annotated_classes_are_taken_as_used() {
    assert!(warnings(LOMBOK).is_empty());
}
