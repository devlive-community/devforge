use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::reindent;
use crate::{ExtractKind, Extracting, Project, Rename, SourceFile};

const CART: &str = "package shop;
public class Cart {
    private int count;

    int total(int price, int tax) {
        int sum = price * count;
        sum = sum + tax;
        System.out.println(sum);
        return sum;
    }

    void loop(int limit) {
        for (int i = 0; i < limit; i++) {
            if (i > 3) {
                break;
            }
            if (i < 1) {
                return;
            }
        }
    }

    static <T> T first(java.util.List<T> items) {
        T head = items.get(0);
        return head;
    }

    int both(int a) {
        int x = a + 1;
        int y = a + 2;
        return x + y;
    }

    void log(String text) {}
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    classes.add_class("java.lang.String");
    Project::new(classes, vec![Arc::new(file())])
}

fn file() -> SourceFile {
    SourceFile::parse(PathBuf::from("/src/shop/Cart.java"), CART.to_string())
}

/// The bytes from the start of `from` to the end of `to`.
fn span(from: &str, to: &str) -> (usize, usize) {
    let start = CART.find(from).expect("from");
    let end = CART[start..].find(to).expect("to") + start + to.len();
    (start, end)
}

fn applied(rename: &Rename) -> String {
    let mut text = CART.to_string();
    for edit in rename.edits.iter().rev() {
        assert_eq!(&text[edit.start..edit.end], edit.old);
        text.replace_range(edit.start..edit.end, &edit.text);
    }
    text
}

fn extract(from: &str, to: &str, name: &str) -> Result<Rename, &'static str> {
    let (start, end) = span(from, to);
    project().extract(&file(), ExtractKind::Method, start, end, name, false)
}

#[test]
fn statements_become_a_method_taking_what_they_read_and_giving_back_what_follows_needs() {
    let (start, end) = span("int sum = price", "sum + tax;");
    let Extracting::Target(target) =
        project().prepare_extract(&file(), ExtractKind::Method, start, end)
    else {
        panic!("a target");
    };
    assert_eq!(target.type_name, "int");
    assert_eq!(target.parameters, ["int price", "int tax"]);
    assert_eq!(target.names, ["extracted"]);
    let text = applied(&extract("int sum = price", "sum + tax;", "sumOf").expect("extracted"));
    assert!(
        text.contains("        int sum = sumOf(price, tax);\n        System.out.println(sum);")
    );
    assert!(text.contains(
        "        return sum;
    }

    private int sumOf(int price, int tax) {
        int sum = price * count;
        sum = sum + tax;
        return sum;
    }
"
    ));
}

#[test]
fn a_local_assigned_and_read_after_is_returned_to_it() {
    let text = applied(&extract("sum = sum + tax;", "println(sum);", "addTax").expect("extracted"));
    assert!(text.contains("        sum = addTax(sum, tax);\n        return sum;"));
    assert!(text.contains("    private int addTax(int sum, int tax) {\n        sum = sum + tax;\n        System.out.println(sum);\n        return sum;\n    }"));
}

#[test]
fn an_expression_becomes_a_method_returning_it() {
    let text = applied(&extract("price * count", "price * count", "cost").expect("extracted"));
    assert!(text.contains("int sum = cost(price);"));
    assert!(
        text.contains("    private int cost(int price) {\n        return price * count;\n    }")
    );
}

#[test]
fn code_that_leaves_by_return_or_break_stays() {
    assert_eq!(
        extract("if (i < 1)", "return;\n            }", "check").map(|_| ()),
        Err("java.extract.method.returns")
    );
    assert_eq!(
        extract("if (i > 3)", "break;\n            }", "check").map(|_| ()),
        Err("java.extract.method.jumps")
    );
}

#[test]
fn two_values_needed_after_cannot_be_returned() {
    assert_eq!(
        extract("int x = a + 1;", "int y = a + 2;", "pair").map(|_| ()),
        Err("java.extract.method.many-outputs")
    );
}

#[test]
fn a_static_generic_method_makes_a_static_generic_one() {
    let text = applied(&extract("T head = items", "get(0);", "firstOf").expect("extracted"));
    assert!(text.contains("        T head = firstOf(items);\n        return head;"));
    assert!(text.contains("    private static <T> T firstOf(List<T> items) {"));
    assert!(
        text.starts_with("package shop;\n\nimport java.util.List;\n"),
        "{text}"
    );
}

#[test]
fn a_selection_that_is_neither_statements_nor_an_expression_is_refused() {
    let (start, end) = span("int sum = price", "sum = sum");
    assert_eq!(
        project().prepare_extract(&file(), ExtractKind::Method, start, end),
        Extracting::Problem("java.extract.method.not-code")
    );
}

#[test]
fn lines_move_to_the_new_indent() {
    assert_eq!(
        reindent(
            "if (a) {\n            b();\n        }",
            "        ",
            "    ",
            true
        ),
        "    if (a) {\n        b();\n    }"
    );
}
