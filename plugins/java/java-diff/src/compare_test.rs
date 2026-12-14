use std::collections::HashMap;

use super::{Difference, Stats, compare, line_col};
use crate::fact::Fact;

fn fact(kind: &str, key: &str, value: &str) -> Fact {
    Fact::new("/p/A.java", kind, key, value)
}

#[test]
fn facts_agree_differ_or_have_one_side_only() {
    let javac = [
        fact("decl", "A#a", "int"),
        fact("decl", "A#b", "long"),
        fact("decl", "A#c", "char"),
        fact("decl", "A#d", "?"),
        fact("name", "10", "outside"),
        fact("name", "20", "4"),
    ];
    let native = [
        fact("decl", "A#a", "int"),
        fact("decl", "A#b", "int"),
        fact("decl", "A#d", "A"),
        fact("decl", "A#e", "byte"),
        fact("name", "20", "4"),
    ];
    let report = compare(&javac, &native);
    assert_eq!(
        report.kinds["decl"],
        Stats {
            agree: 1,
            differ: 1,
            missing: 1,
            extra: 1,
            skipped: 1
        }
    );
    assert_eq!(
        report.kinds["name"],
        Stats {
            agree: 2,
            ..Stats::default()
        },
        "a field is outside without DevForge saying so"
    );
    let keys: Vec<(&str, Option<&str>, Option<&str>)> = report
        .differences
        .iter()
        .map(|d| (d.key.as_str(), d.javac.as_deref(), d.native.as_deref()))
        .collect();
    assert_eq!(
        keys,
        [
            ("A#b", Some("long"), Some("int")),
            ("A#c", Some("char"), None),
            ("A#e", None, Some("byte")),
        ]
    );
    assert!((report.agreement() - 3.0 / 6.0).abs() < 1e-9);
}

#[test]
fn a_local_that_devforge_takes_for_a_field_is_missing() {
    let report = compare(&[fact("name", "20", "4")], &[]);
    assert_eq!(report.kinds["name"].missing, 1);
}

#[test]
fn nothing_compared_is_full_agreement() {
    assert!((compare(&[], &[]).agreement() - 1.0).abs() < 1e-9);
}

#[test]
fn offsets_are_shown_as_lines_and_columns() {
    assert_eq!(line_col("ab\ncdé\nx", 0), "1:1");
    assert_eq!(line_col("ab\ncdé\nx", 4), "2:2");
    assert_eq!(line_col("ab\ncdé\nx", 8), "3:1");
    let texts = HashMap::from([("/p/A.java".to_string(), "int a;\nint b = a;".to_string())]);
    let name = Difference {
        file: "/p/A.java".into(),
        kind: "name".into(),
        key: "15".into(),
        javac: Some("4".into()),
        native: None,
    };
    assert_eq!(
        name.describe(&texts, "/p"),
        "A.java:2:9 name: javac 1:5, DevForge -"
    );
    let decl = Difference {
        file: "/p/A.java".into(),
        kind: "decl".into(),
        key: "A#f".into(),
        javac: Some("int".into()),
        native: Some("long".into()),
    };
    assert_eq!(
        decl.describe(&texts, "/p"),
        "A.java:A#f decl: javac int, DevForge long"
    );
}

#[test]
fn the_report_counts_by_kind_and_lists_differences() {
    let report = compare(
        &[fact("decl", "A#a", "int")],
        &[fact("decl", "A#a", "long")],
    );
    let text = report.render(&HashMap::new(), "/p", 10);
    assert!(text.contains("decl"), "{text}");
    assert!(text.contains("agreement 0.000%"), "{text}");
    assert!(
        text.contains("A.java:A#a decl: javac int, DevForge long"),
        "{text}"
    );
    let none = report.render(&HashMap::new(), "/p", 0);
    assert!(none.contains("... and 1 more differences"), "{none}");
}
