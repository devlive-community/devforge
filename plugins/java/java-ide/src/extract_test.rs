use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use super::{constant_name, suggestions};
use crate::{ExtractKind, Extracting, Project, Rename, SourceFile};

const ORDER: &str = "package shop;
public class Order {
    private int count;
    private final int price = 5;

    int total(int tax) {
        int base = price * count + tax;
        if (base > 100) {
            return price * count;
        }
        return base;
    }

    void wait(int limit) {
        int tries = 0;
        while (tries < limit * 2) {
            tries++;
        }
        Runnable run = () -> System.out.println(limit + 1);
        length(\"items\");
    }

    int length(String text) {
        return text.length();
    }

    void report() {
        log(\"done\");
        int ms = 60 * 1000;
    }

    void log(String text) {}

    int scaled(int width) {
        return width * 3 + 1;
    }

    int both(int a, int b) {
        return scaled(a + b) + scaled(b);
    }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    classes.add_class("java.lang.String");
    Project::new(classes, vec![Arc::new(file(ORDER))])
}

fn file(text: &str) -> SourceFile {
    SourceFile::parse(PathBuf::from("/src/shop/Order.java"), text.to_string())
}

/// The byte range of the `nth` (from 0) `written` of the text.
fn at(written: &str, nth: usize) -> (usize, usize) {
    let start = ORDER
        .match_indices(written)
        .nth(nth)
        .map(|(at, _)| at)
        .expect("written");
    (start, start + written.len())
}

/// The text with the edits made.
fn applied(rename: &Rename) -> String {
    let mut text = ORDER.to_string();
    for edit in rename.edits.iter().rev() {
        assert_eq!(&text[edit.start..edit.end], edit.old);
        text.replace_range(edit.start..edit.end, &edit.text);
    }
    text
}

fn extract(kind: ExtractKind, written: &str, nth: usize, name: &str, all: bool) -> Rename {
    let (start, end) = at(written, nth);
    project()
        .extract(&file(ORDER), kind, start, end, name, all)
        .expect("extracted")
}

#[test]
fn a_variable_is_declared_before_the_statement() {
    let (start, end) = at("price * count", 0);
    let Extracting::Target(target) =
        project().prepare_extract(&file(ORDER), ExtractKind::Variable, start, end)
    else {
        panic!("a target");
    };
    assert_eq!(target.type_name, "int");
    assert_eq!(target.occurrences, 2);
    assert_eq!(target.names[0], "number");
    let text = applied(&extract(
        ExtractKind::Variable,
        "price * count",
        0,
        "amount",
        false,
    ));
    assert!(text.contains("        int amount = price * count;\n        int base = amount + tax;"));
    assert!(text.contains("return price * count;"));
}

#[test]
fn every_occurrence_can_be_replaced() {
    let text = applied(&extract(
        ExtractKind::Variable,
        "price * count",
        1,
        "amount",
        true,
    ));
    assert!(text.contains("int amount = price * count;\n        int base = amount + tax;"));
    assert!(text.contains("return amount;"));
}

#[test]
fn with_nothing_selected_the_expressions_around_the_cursor_are_offered() {
    let (start, _) = at("count + tax", 0);
    let Extracting::Choose(choices) =
        project().prepare_extract(&file(ORDER), ExtractKind::Variable, start, start)
    else {
        panic!("choices");
    };
    let texts: Vec<&str> = choices.iter().map(|c| c.text.as_str()).collect();
    assert_eq!(texts, ["count", "price * count", "price * count + tax"]);
}

#[test]
fn a_statement_that_is_only_the_expression_becomes_the_declaration() {
    let text = applied(&extract(
        ExtractKind::Variable,
        "length(\"items\")",
        0,
        "size",
        false,
    ));
    assert!(text.contains("        int size = length(\"items\");\n    }"));
}

#[test]
fn what_cannot_be_extracted_says_why() {
    let problem = |kind, written: &str| {
        let (start, end) = at(written, 0);
        project().prepare_extract(&file(ORDER), kind, start, end)
    };
    assert_eq!(
        problem(ExtractKind::Variable, "log(\"done\")"),
        Extracting::Problem("java.extract.void")
    );
    // Found, but not taken out of a lambda without a block.
    assert!(matches!(
        problem(ExtractKind::Variable, "limit + 1"),
        Extracting::Target(_)
    ));
    let (start, end) = at("limit + 1", 0);
    assert_eq!(
        project().extract(
            &file(ORDER),
            ExtractKind::Variable,
            start,
            end,
            "next",
            false
        ),
        Err("java.extract.in-lambda")
    );
    assert_eq!(
        problem(ExtractKind::Constant, "price * count"),
        Extracting::Problem("java.extract.constant.uses-instance")
    );
    assert_eq!(
        problem(ExtractKind::Variable, "price *"),
        Extracting::Problem("java.extract.not-expression")
    );
}

#[test]
fn an_expression_in_a_loop_condition_is_warned_about() {
    let rename = extract(ExtractKind::Variable, "limit * 2", 0, "most", false);
    assert_eq!(rename.conflicts.len(), 1);
    assert_eq!(rename.conflicts[0].key, "java.extract.evaluated-once");
    assert_eq!(rename.conflicts[0].severity, "warning");
}

#[test]
fn a_constant_goes_after_the_fields() {
    let text = applied(&extract(
        ExtractKind::Constant,
        "60 * 1000",
        0,
        "MINUTE",
        false,
    ));
    assert!(text.contains(
        "    private final int price = 5;\n    private static final int MINUTE = 60 * 1000;\n"
    ));
    assert!(text.contains("int ms = MINUTE;"));
}

#[test]
fn a_field_read_from_locals_is_set_where_the_expression_was() {
    let text = applied(&extract(
        ExtractKind::Field,
        "price * count + tax",
        0,
        "sum",
        false,
    ));
    assert!(text.contains("    private final int price = 5;\n    private int sum;\n"));
    assert!(text.contains("        sum = price * count + tax;\n        int base = sum;"));
}

#[test]
fn a_constant_value_makes_a_final_field() {
    let text = applied(&extract(
        ExtractKind::Field,
        "60 * 1000",
        0,
        "minute",
        false,
    ));
    assert!(text.contains("    private final int minute = 60 * 1000;\n"));
}

#[test]
fn a_parameter_is_passed_by_every_caller() {
    let rename = extract(ExtractKind::Parameter, "width * 3", 0, "tripled", false);
    let text = applied(&rename);
    assert!(text.contains("int scaled(int width, int tripled) {\n        return tripled + 1;"));
    assert!(text.contains("return scaled(a + b, (a + b) * 3) + scaled(b, b * 3);"));
    assert!(rename.conflicts.is_empty());
}

#[test]
fn a_parameter_cannot_take_what_only_the_body_has() {
    let (start, end) = at("base > 100", 0);
    assert_eq!(
        project().prepare_extract(&file(ORDER), ExtractKind::Parameter, start, end),
        Extracting::Problem("java.extract.parameter.uses-locals")
    );
}

#[test]
fn names_are_made_from_the_expression_and_its_type() {
    assert_eq!(suggestions(None, "order.getItems()"), ["items", "value"]);
    assert_eq!(suggestions(None, "this.count"), ["count", "value"]);
    assert_eq!(constant_name("minuteInMillis"), "MINUTE_IN_MILLIS");
}
