use std::path::Path;

use super::*;
use crate::project::{Projects, Texts};

fn problems_of(files: &[(&str, &str)], text: &str) -> Vec<(String, &'static str)> {
    let dir = tempfile::tempdir().expect("dir");
    for (path, text) in files {
        std::fs::write(dir.path().join(path), text).expect("written");
    }
    let main = dir.path().join("main.proto");
    let world = Projects::default().world(Some(dir.path()), &main, text, &Texts::new());
    let structure = analyze(text, &world.current().file, Some(&world));
    let found = structure.diagnostics.into_iter();
    found
        .map(|d| (text[d.start..d.end].to_string(), d.key))
        .collect()
}

fn said(text: &str) -> Vec<(String, &'static str)> {
    problems_of(&[], text)
}

#[test]
fn numbers_and_names_are_checked() {
    let text = "syntax = \"proto3\";\nmessage A {\n  reserved 4 to 6;\n  reserved \"old\";\n  int32 a = 1;\n  oneof x { int32 b = 1; }\n  int32 a = 2;\n  int32 old = 5;\n  int32 z = 0;\n  int32 k = 19500;\n}\nenum E { ONE = 1; }";
    let expected = [
        ("1", "protobuf.same-number"),
        ("a", "protobuf.same-name"),
        ("old", "protobuf.reserved-name"),
        ("5", "protobuf.reserved-number"),
        ("0", "protobuf.number-range"),
        ("19500", "protobuf.number-kept"),
        ("1", "protobuf.first-zero"),
    ];
    assert_eq!(said(text), expected.map(|(at, key)| (at.to_string(), key)));
    assert_eq!(
        said("enum E { option allow_alias = true; A = 0; B = 0; }"),
        []
    );
    assert_eq!(said("enum E { A = 0; B = 0; }").len(), 1);
}

#[test]
fn names_are_looked_for_where_the_file_can_see_them() {
    let files = [
        ("money.proto", "package pay;\nmessage Money {}"),
        ("unused.proto", ""),
    ];
    let text = "import \"unused.proto\";\nmessage A { pay.Money m = 1; Nothing n = 2; A a = 3; }";
    let expected = [
        ("import \"unused.proto\";", "protobuf.unused-import"),
        ("pay.Money", "protobuf.not-imported"),
        ("Nothing", "protobuf.unknown-type"),
    ];
    assert_eq!(
        problems_of(&files, text),
        expected.map(|(at, key)| (at.to_string(), key))
    );
    let fine = "import \"money.proto\";\nmessage A { pay.Money m = 1; }\nservice S { rpc Do(A) returns (A); }";
    assert_eq!(problems_of(&files, fine), []);
    let number = "enum E { A = 0; }\nservice S { rpc Do(E) returns (E); }";
    assert_eq!(said(number).len(), 2, "a call takes messages");
}

#[test]
fn nothing_is_called_unknown_while_an_import_is_missing() {
    let text = "import \"validate/validate.proto\";\nmessage A { validate.Rules r = 1; }";
    let expected = (
        "validate/validate.proto".to_string(),
        "protobuf.import-not-found",
    );
    assert_eq!(said(text), [expected]);
}

#[test]
fn the_outline_the_folds_and_the_colors_follow_the_file() {
    let text = "// One\n// two\nmessage A {\n  B b = 1; // b\n  message B {\n  }\n}\nservice S {\n  rpc Do (A) returns (A);\n}\n";
    let world = Projects::default().world(None, Path::new("/p/a.proto"), text, &Texts::new());
    let found = analyze(text, &world.current().file, None);
    let names: Vec<_> = found
        .outline
        .iter()
        .map(|n| (n.name.as_str(), n.children.len()))
        .collect();
    assert_eq!(names, [("A", 2), ("S", 1)]);
    assert_eq!(found.outline[0].children[0].detail.as_deref(), Some("B"));
    assert_eq!(
        found.outline[1].children[0].detail.as_deref(),
        Some("(A) returns (A)")
    );
    let folded: Vec<_> = found
        .folds
        .iter()
        .map(|f| f.of(text).lines().count())
        .collect();
    assert_eq!(folded, [2, 4, 2, 2]);
    let colored = |style: &str| -> Vec<&str> {
        let highlight = found.highlights.iter().find(|h| h.style == style);
        let spans = highlight.map_or(&[][..], |h| h.spans.as_slice());
        spans.chunks(2).map(|s| &text[s[0]..s[1]]).collect()
    };
    assert_eq!(colored("type"), ["A", "B", "B", "S", "A", "A"]);
    assert_eq!(colored("property"), ["b"]);
    assert_eq!(colored("function"), ["Do"]);
    assert_eq!(
        colored("keyword"),
        ["message", "message", "service", "rpc", "returns"]
    );
}
