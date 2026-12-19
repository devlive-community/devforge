use std::path::PathBuf;
use std::sync::Arc;

use devforge_java_resolve::ClassSet;

use crate::{Inlining, Project, Rename, SourceFile};

const PRICES: &str = "package shop;
public class Prices {
    static final int RATE = 2 + 1;
    private int base = 10;

    int total(int count) {
        int each = base + count;
        int twice = each * 2;
        log(each);
        return twice + each;
    }

    int times(int a, int b) {
        return a * b;
    }

    int area(int w) {
        return times(w + 1, w);
    }

    void counter() {
        int n = 0;
        n++;
    }

    void log(int value) {}

    void shout(int value) {
        log(value);
    }

    void tell() {
        shout(RATE);
    }
}
";

const USE: &str = "package shop;
class Use {
    int rate(Prices prices) {
        return Prices.RATE * prices.times(3, 4);
    }
}
";

fn project() -> Project {
    let mut classes = ClassSet::new();
    classes.add_class("java.lang.Object");
    let files = [
        ("/src/shop/Prices.java", PRICES),
        ("/src/shop/Use.java", USE),
    ]
    .map(|(path, text)| Arc::new(SourceFile::parse(PathBuf::from(path), text.to_string())));
    Project::new(classes, files.to_vec())
}

fn prices() -> SourceFile {
    SourceFile::parse(PathBuf::from("/src/shop/Prices.java"), PRICES.to_string())
}

fn at(written: &str, nth: usize) -> usize {
    PRICES.match_indices(written).nth(nth).expect("written").0
}

/// Each file's text with the edits made, Prices first.
fn applied(rename: &Rename) -> (String, String) {
    let mut texts = [PRICES.to_string(), USE.to_string()];
    for edit in rename.edits.iter().rev() {
        let index = usize::from(edit.path.ends_with("Use.java"));
        let text = &mut texts[index];
        assert_eq!(&text[edit.start..edit.end], edit.old);
        text.replace_range(edit.start..edit.end, &edit.text);
    }
    let [prices, using] = texts;
    (prices, using)
}

#[test]
fn a_variable_is_written_out_in_parentheses_where_needed_and_its_declaration_goes() {
    let offset = at("each = base", 0);
    assert_eq!(
        project().prepare_inline(&prices(), offset),
        Inlining::Target {
            kind: "variable",
            name: "each".to_string(),
            occurrences: 3,
            here: false,
        }
    );
    let rename = project().inline(&prices(), offset, true).expect("inlined");
    let (text, _) = applied(&rename);
    assert!(text.contains(
        "    int total(int count) {\n        int twice = (base + count) * 2;\n        log(base + count);\n        return twice + (base + count);\n    }"
    ));
    assert!(rename.conflicts.is_empty());
}

#[test]
fn one_use_can_be_inlined_alone() {
    let offset = at("log(each)", 0) + 4;
    let Inlining::Target { here, .. } = project().prepare_inline(&prices(), offset) else {
        panic!("a target");
    };
    assert!(here);
    let (text, _) = applied(&project().inline(&prices(), offset, false).expect("inlined"));
    assert!(text.contains("int each = base + count;"));
    assert!(text.contains("log(base + count);"));
    assert!(text.contains("int twice = each * 2;"));
}

#[test]
fn a_variable_written_again_is_refused() {
    assert_eq!(
        project().prepare_inline(&prices(), at("n = 0", 0)),
        Inlining::Problem("java.inline.written")
    );
}

#[test]
fn a_method_call_gets_the_body_with_the_arguments() {
    let rename = project()
        .inline(&prices(), at("times(int a", 0), true)
        .expect("inlined");
    let (text, using) = applied(&rename);
    assert!(text.contains("return (w + 1) * w;"));
    assert!(!text.contains("int times("));
    assert!(using.contains("return Prices.RATE * (3 * 4);"));
    assert!(rename.conflicts.is_empty());
}

#[test]
fn a_void_method_is_inlined_as_a_statement() {
    let (text, _) = applied(
        &project()
            .inline(&prices(), at("shout(int", 0), true)
            .expect("inlined"),
    );
    assert!(text.contains("    void tell() {\n        log(RATE);\n    }"));
    assert!(!text.contains("void shout"));
}

#[test]
fn a_constant_is_written_out_everywhere() {
    let rename = project()
        .inline(&prices(), at("RATE = 2", 0), true)
        .expect("inlined");
    let (text, using) = applied(&rename);
    assert!(!text.contains("static final int RATE"));
    assert!(text.contains("shout(2 + 1);"));
    assert!(using.contains("return (2 + 1) * prices.times(3, 4);"));
}

#[test]
fn a_method_whose_body_is_more_than_one_expression_is_refused() {
    assert_eq!(
        project().prepare_inline(&prices(), at("total(int", 0)),
        Inlining::Problem("java.inline.method.complex")
    );
}
